//! Starting a turn: the agent's command, arguments and input built from the chat, its process
//! spawned, and the watch that retires it once it has sat idle.

use crate::core::system::Locked;
use crate::core::Error;
use super::running::Starting;
use super::running::{LiveSettings, NativeTurn, Pending, Settings, TurnRequest};
use super::turn::{Turn, assistant_message};
use super::watch::{Watched, watch};
use crate::core::orchestration::turn::end::{log_cli_version, turn_hooks};

#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::Mutex;

use crate::core::orchestration::changes::attribution::Attribution;
use crate::core::extensions::hooks::HookEvent;
use crate::core::provider::{self, AgentKind, ProviderKind, TurnSpec};
use crate::core::system::processes::scope;
use crate::core::Core;
use crate::core::events::ChatEvent;
use crate::core::system::now_ms;
use crate::core::chats::Role;
use crate::core::logging::{AGENT_LOG, Data, Source};
use crate::core::settings::LogLevel;
use crate::core::orchestration::changes::checkpoint;
use crate::core::orchestration::output::ingest::{Wake, ingest};
use crate::core::orchestration::turn::process::AgentStdin;
use crate::core::orchestration::turn::process::Interrupts;
use crate::core::orchestration::turn::process::read_stderr_tail;
use crate::core::orchestration::turn::process::Stdin;
use crate::core::orchestration::turn::process::write_line;
use crate::core::orchestration::messages::queue::Queue;
use crate::core::orchestration::messages::queue::Steers;
use crate::core::orchestration::Runner;
use crate::core::orchestration::tasks::subagents::Controls;

/// Refuses a turn in a chat whose agent is replying, rather than starting a second agent beside
/// it that nothing could stop.
const ALREADY_REPLYING: &str = "This chat already has a reply running";

impl Runner {
    pub(crate) fn start_turn(&self, core: &Arc<Core>, request: TurnRequest) -> Result<(), Error> {
        let starting = Starting::claim(self, &request.chat_id)?;
        self.start_claimed(core, request, starting)
    }

    /// Starts the turn in a chat the caller has claimed, as one that changes the chat first
    /// does, so that no other turn starts in it between the change and this one.
    pub(in crate::core::orchestration) fn start_claimed(
        &self,
        core: &Arc<Core>,
        request: TurnRequest,
        starting: Starting<'_>,
    ) -> Result<(), Error> {
        let TurnRequest {
            chat_id,
            text,
            attachments,
            images,
            resumes,
        } = request;
        let _starting = starting;
        // Whoever asked may have checked before another turn started here.
        if self.is_running(&chat_id) {
            return Err(ALREADY_REPLYING.into());
        }
        // A turn of its own (a /goal, a compaction) replaces an idle agent process.
        self.replace_idle(&chat_id);
        let (
            agent,
            root,
            session_id,
            model,
            mode,
            effort,
            compact_window,
            context,
            point,
            project_id,
            checkpoint,
        ) = {
            let (
                agent,
                session_id,
                model,
                mode,
                effort,
                chat_compact_window,
                project_id,
                parent_chat_id,
                first_turn,
                end,
                checkpoint,
                maybe_fresh,
                reconstruct_chat,
            ) = core
                .store
                .with_chat(&chat_id, |chat| {
                    let end = if resumes {
                        chat.messages.len()
                    } else {
                        chat.messages
                            .iter()
                            .rposition(|m| m.role == Role::User && !m.queued)
                            .unwrap_or(chat.messages.len())
                    };
                    let maybe_fresh =
                        chat.context_pending || (end > 0 && chat.session_id.is_none());
                    let first_turn = chat.session_id.is_none()
                        && !chat.messages.iter().any(|m| m.role == Role::Assistant);
                    let checkpoint = chat.project_id.is_some().then(|| {
                        chat.messages
                            .iter()
                            .rev()
                            .find(|m| m.role == Role::User && !m.queued)
                            .map(|m| m.id.clone())
                    });
                    (
                        chat.agent,
                        chat.session_id.clone(),
                        chat.model.clone(),
                        chat.access_mode,
                        chat.effort
                            .clone()
                            .filter(|level| chat.agent.allows_effort(level)),
                        chat.compact_window,
                        chat.project_id.clone(),
                        chat.parent.as_ref().map(|p| p.chat_id.clone()),
                        first_turn,
                        end,
                        checkpoint.flatten(),
                        maybe_fresh,
                        maybe_fresh.then(|| chat.clone()),
                    )
                })
                .ok_or(crate::core::chats::NOT_FOUND)?;
            // A resume point belongs to the native Claude session. Room
            // members have their own attributed history, separate from this chat.
            let point = (agent.capabilities().resume_points && session_id.is_some())
                .then(|| core.resume_point(&chat_id))
                .flatten();
            let settings = core.store.settings();
            let root = if let Some(id) = &project_id {
                let project = settings
                    .projects
                    .iter()
                    .find(|p| &p.id == id)
                    .ok_or("Project not found")?;
                // Spawning in a missing folder fails with a bare "No such file or directory". A
                // folder on an SSH host is found missing there, when the helper changes into it.
                if !crate::core::system::ssh::is_remote(&project.path)
                    && !std::path::Path::new(&project.path).is_dir()
                {
                    return Err(format!(
                        "The {} project's folder, {}, no longer exists",
                        project.name, project.path
                    )
                    .into());
                }
                // Its start is claimed already, so a step that begins from here on sees it.
                if core.worktree_step_running(&chat_id, parent_chat_id.as_deref()) {
                    return Err(
                        "Patchwork is merging, updating or discarding this task's worktree; send again once it's done"
                            .into(),
                    );
                }
                core.turn_root(
                    &chat_id,
                    parent_chat_id.as_deref(),
                    first_turn,
                    id,
                    &project.path,
                )
                .map_err(|e| e.to_string())?
            } else {
                let dir = core.chat_dir(&chat_id);
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                dir.to_string_lossy().into_owned()
            };
            let compact_window =
                chat_compact_window.unwrap_or_else(|| settings.tokens.compact_window(agent));
            let fresh = point.is_none() && maybe_fresh && core.room(&chat_id).is_none();
            let context = reconstruct_chat
                .as_ref()
                .filter(|_| fresh)
                .map(|chat| {
                    crate::core::chats::continuity::reconstruct(
                        chat,
                        end,
                        crate::core::system::ssh::here(&root),
                        compact_window,
                        &text,
                    )
                })
                .transpose()?;
            (
                agent,
                root,
                if fresh { None } else { session_id },
                model,
                mode,
                effort,
                compact_window,
                context,
                point,
                project_id,
                checkpoint,
            )
        };
        let sends_context = context.is_some();
        // Held until the turn's process is started, so signing in, signing out or removing an
        // account cannot happen between the check below and the launch.
        let _account_auth = crate::core::accounts::auth_guard();
        // Checked before anything of the agent's runs, so none of it runs on another account.
        let account = if crate::core::accounts::supports_accounts(agent) {
            Some(core.chat_account_for(&chat_id, agent)?)
        } else {
            None
        };
        if let Some(account) = &account {
            if !account.is_own() && crate::core::system::ssh::is_remote(&root) {
                return Err(format!(
                    "{} is signed in on this computer, so it can't run a task on an SSH host. Pick \
                     {} own sign-in for this task",
                    account.name,
                    agent.identity().title
                )
                .into());
            }
            crate::core::accounts::check_account(account)?;
        }
        if agent == AgentKind::Grok
            && !crate::core::system::ssh::is_remote(&root)
            && let Some(model) = model.as_deref()
        {
            let profile = account
                .as_ref()
                .and_then(crate::core::accounts::Account::profile);
            crate::providers::grok::probe::check_model_access(profile, model)
                .map_err(crate::core::Error::from)?;
        }
        // Claude restores a goal of its own on resume, which Patchwork's would run beside. Each
        // session is checked once.
        let checked = format!("claude-goal-checked:{chat_id}");
        let own_goal = crate::core::orchestration::goal::own(&core.store, &chat_id);
        if agent.capabilities().restores_own_goal
            && let Some(session) = &session_id
            && !crate::core::system::ssh::is_remote(&root)
            && own_goal != Some(true)
            && (own_goal.is_some()
                || core.store.state(&checked).as_deref() != Some(session.as_str()))
        {
            agent
                .provider()
                .clear_own_goal(session, &root, compact_window, account.as_ref());
            if let Err(e) = core.store.set_state(&checked, session) {
                log::warn!(error:% = e; "failed to note a checked Claude session: {{error}}");
            }
        }
        let settings = core.store.settings();
        // A chat app's dispatcher has Patchwork's chat tools and nothing of the computer, which
        // only the agents that can be launched without their own tools can promise.
        let dispatcher = core.is_dispatcher(&chat_id);
        if dispatcher && !agent.capabilities().dispatches {
            return Err("A chat app's own chat runs on Claude or Patchwork's agent only,                         since the others cannot be kept from the computer.                         Switch it with /agent claude, or start a chat in a project with /new <project>"
                .into());
        }
        let skills = if dispatcher {
            Vec::new()
        } else {
            crate::core::extensions::skills::enabled_in_project(
                &settings,
                Some(std::path::Path::new(&root)),
            )
        };
        if own_goal == Some(false) {
            crate::core::orchestration::goal::forget_own(&core.store, &chat_id);
        }
        let hands_goal = agent == AgentKind::Claude
            && matches!(
                provider::goal_command(&text),
                Some(provider::GoalCommand::Set(_) | provider::GoalCommand::Resume)
            );
        let own_goal = hands_goal
            && !dispatcher
            && !sends_context
            && !crate::core::system::ssh::is_remote(&root)
            && provider::claude::launch::runs_goals();
        if own_goal {
            crate::core::orchestration::goal::hand_to_own(&core.store, &chat_id);
        } else if hands_goal {
            crate::core::orchestration::goal::forget_own(&core.store, &chat_id);
        }
        // A /goal that sets or resumes the goal reaches the agent as the goal's brief.
        let text = crate::core::orchestration::goal::agent_text(&core.store, &chat_id, text);
        let own_text = own_goal.then(|| text.clone());
        let native_goal_objective = if agent.capabilities().native_goals {
            match provider::goal_command(&text) {
                Some(provider::GoalCommand::Set(objective)) => Some(objective.to_owned()),
                _ => None,
            }
        } else {
            None
        };
        let native_goal = agent
            .capabilities()
            .native_goals
            .then(|| {
                core.store
                    .with_chat_as_held(&chat_id, |chat| chat.goal.clone())
                    .flatten()
            })
            .flatten();
        let native_goal_paused = native_goal
            .as_ref()
            .map(|goal| goal.status != crate::core::chats::GoalStatus::Active);
        let native_goal_question_resume = native_goal
            .filter(|goal| {
                goal.status == crate::core::chats::GoalStatus::Active
                    && (session_id.is_none()
                        || crate::core::orchestration::goal::question_paused(
                            &core.store,
                            &chat_id,
                            goal,
                        ))
            })
            .map(|goal| goal.objective);
        let (text, native_goal_objective, native_goal_question_resume) = match native_goal_objective
        {
            Some(objective) if context.is_some() => (
                crate::core::orchestration::goal::handed_over(&objective),
                None,
                Some(objective),
            ),
            objective => (text, objective, native_goal_question_resume),
        };
        // A message that names a skill as "$name" anywhere reaches the agent in the form it runs.
        let text = match crate::core::extensions::skills::invoked(&text, &skills) {
            Some((skill, rest)) => crate::core::extensions::skills::invocation(agent, &skill, rest),
            None => text,
        };
        // And with the roles of the custom agents it summons as "&name", and the chat's own.
        let text = if dispatcher {
            text
        } else {
            let (text, switched) = core.summon_agents(&chat_id, text, session_id.is_none());
            core.told_role(&chat_id, switched);
            text
        };
        let text = core.chat_app_voice(&chat_id, text, session_id.is_none(), agent);
        let text = core.voice_call_prompt(&chat_id, text);
        let text = core.worktree_brief(&chat_id, text, session_id.is_none());
        let text = core.room_brief(&chat_id, text, session_id.is_none(), resumes);
        let text = core.chat_app_context(&chat_id, text);
        let text = match own_text {
            Some(own) if !text.starts_with(own.as_str()) => {
                crate::core::orchestration::goal::forget_own(&core.store, &chat_id);
                text.replacen(
                    own.as_str(),
                    &crate::core::orchestration::goal::briefed(&own),
                    1,
                )
            }
            _ => text,
        };
        // What the spec carries; an agent that takes its instructions at launch carries none.
        let instructions = if dispatcher {
            Some(crate::core::chats::tools::DISPATCHER.to_string())
        } else {
            agent.provider().instructions(&settings, &skills)
        };
        // Some CLIs load skills from a folder of their own; Claude's come with its launch.
        let skills_dir = agent
            .capabilities()
            .skills_folder
            .filter(|_| !dispatcher)
            .and_then(|cli| crate::core::extensions::skills::sync(&settings, cli))
            .map(|cli| cli.join("skills").to_string_lossy().into_owned());
        // A dispatcher runs none of the user's hooks or custom agents, which could run commands.
        let (guarded, hooks) = if dispatcher {
            (Vec::new(), Vec::new())
        } else {
            (
                crate::core::permissions::guarded(&settings.permissions, project_id.as_deref()),
                crate::core::extensions::hooks::agent_hooks(&settings),
            )
        };
        // The custom agents, for the CLIs that can start them as subagents.
        let agents = if !dispatcher && agent.capabilities().custom_agents {
            core.chat_agents(&chat_id)
        } else {
            Vec::new()
        };
        let vision_model = settings.vision.clone();
        let step_limit = settings.turn_step_limit;
        let token_limit = settings.turn_token_limit;
        let reply_idle_minutes = settings.reply_idle_minutes;
        let spec = TurnSpec {
            agent,
            root: crate::core::system::ssh::here(&root),
            host: crate::core::system::ssh::split(&root).map(|at| at.host),
            chat_id: &chat_id,
            session_id: session_id.as_deref(),
            model: model.as_deref(),
            vision_model: vision_model.as_ref(),
            text: &text,
            history: context.as_ref(),
            native_goal_objective: native_goal_objective.as_deref(),
            native_goal_paused,
            native_goal_question_resume: native_goal_question_resume.as_deref(),
            mode,
            effort: effort.as_deref(),
            compact_window,
            step_limit,
            token_limit,
            reply_idle_minutes,
            attachments: &attachments,
            images: &images,
            instructions: instructions.as_deref(),
            skills_dir: skills_dir.as_deref(),
            guarded: &guarded,
            agents: &agents,
            hooks: &hooks,
            dispatcher,
        };

        // Agents often edit files through the shell, so changes are also found by
        // comparing git state before and after the turn.
        let (baseline, head) = Attribution::snapshot(&root);
        let attribution = Attribution::shared(baseline, head);
        if !resumes {
            turn_hooks(
                core,
                HookEvent::UserPromptSubmit,
                &chat_id,
                &root,
                agent,
                None,
            );
            if let Some(message_id) = &checkpoint {
                checkpoint::capture(&root, &chat_id, message_id);
            }
        }
        let mut args = provider::turn_args(agent, &spec);
        if let Some(account) = &account {
            args.extend(crate::core::accounts::command_args(account));
        }
        args.extend(agent.provider().launch_args(&provider::TurnLaunch {
            settings: &settings,
            hooks: &hooks,
            agents: &agents,
            root: &root,
            dispatcher,
            point: point.as_ref(),
            fast: crate::core::agent_tools::fast_mode(core, &chat_id),
        }));
        if let Some(why) = provider::hooks::unguarded(agent, &args) {
            return Err(why.into());
        }
        let mut input = provider::turn_input(agent, &spec);
        if let Some(host) = spec.host {
            crate::core::system::ssh::relay_reaches(host)?;
            // The files the input names, such as attachments and where sessions are kept, as the
            // agent on the host finds them.
            input = input
                .iter()
                .map(|line| crate::core::system::ssh::mirrored(host, line))
                .collect::<Result<_, _>>()?;
        }
        // A project on an SSH host runs its agent there, under Patchwork's helper, which stops it
        // when the connection ends, so no scope is made for it here.
        let remote = crate::core::system::ssh::is_remote(&root);
        let (mut cmd, scope) = if remote {
            (provider::remote_turn_command(agent)?, None)
        } else {
            scope::scoped(provider::turn_command(agent)?)
        };
        // The variables set on the CLI's Details page. Patchwork's own, set after, win.
        let user_env = settings.agent_vars(agent);
        cmd.envs(user_env.iter().map(|(k, v)| (k, v)));
        let shell = provider::agent_shell(agent);
        cmd.envs(
            agent
                .provider()
                .launch_env(&spec, shell.as_deref(), &user_env),
        );
        if let Some(shell) = shell {
            cmd.env("SHELL", shell);
        }
        cmd.args(&args)
            .envs(provider::turn_env(agent, &spec))
            .envs(crate::core::permissions::hook::env(
                agent,
                &chat_id,
                crate::core::system::ssh::here(&root),
            ))
            .current_dir(&root);
        if !remote {
            cmd.envs(core.worktree_env(&root))
                .envs(crate::git::long_paths_env());
        }
        // Another provider's key is not this agent's to read, nor its commands'.
        let vision = spec
            .vision_model
            .filter(|vision| vision.agent != AgentKind::Antigravity)
            .map(|vision| vision.agent);
        for var in provider::withheld_env(agent, vision) {
            cmd.env_remove(var);
        }
        // Last, so nothing above signs the agent in to another account.
        if let Some(account) = &account {
            crate::core::accounts::apply_command(account, &mut cmd);
        }
        let mut cmd = crate::core::system::ssh::supervised(cmd)?;
        cmd.stdin(if input.is_empty() {
            Stdio::null()
        } else {
            Stdio::piped()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
        #[cfg(unix)]
        cmd.process_group(0);
        let size = provider::command_size::CommandSize::of(&cmd);
        // One line per turn in main.log, so a report says which agent and model a chat ran
        // with even when the agent log is off. Counts and sizes only: no prompt or path.
        log::info!(
            chat:% = chat_id, agent:? = agent, model:% = model.as_deref().unwrap_or("default"),
            effort:% = effort.as_deref().unwrap_or("default"),
            resumed:% = session_id.is_some(), remote:% = remote, agents:% = agents.len(),
            hooks:% = hooks.len(), args:% = size.args, chars:% = size.total;
            "turn: chat {{chat}} on {{agent}}, model {{model}}, effort {{effort}}, resumed \
             {{resumed}}, remote {{remote}}, {{agents}} custom agents, {{hooks}} hooks, \
             {{args}} arguments, {{chars}} chars"
        );
        // Windows answers a command line past its limit with only "The filename or extension is
        // too long", so it is refused before it starts, with what makes it long.
        let mut child = provider::command_size::spawn(&mut cmd, &format!("the {agent:?} agent"))
            .map_err(|e| {
                let meaning = e
                    .raw_os_error()
                    .and_then(provider::command_size::os_error_meaning)
                    .map(|m| format!(": {m}"))
                    .unwrap_or_default();
                format!("Failed to start agent: {e}{meaning}")
            })?;
        let pid = child.id();
        if AGENT_LOG.logs(LogLevel::Info) {
            // Below Trace only flags are kept, since an argument can be the prompt.
            let trace = AGENT_LOG.logs(LogLevel::Trace);
            let args: Vec<String> = args
                .iter()
                .map(|a| {
                    if trace || a.starts_with('-') {
                        a.clone()
                    } else {
                        format!("<{} chars>", a.chars().count())
                    }
                })
                .collect();
            let started = format!(
                "{} in {root}: {} {}",
                cmd.get_program().to_string_lossy(),
                args.join(" "),
                if session_id.is_some() {
                    "(resumed)"
                } else {
                    ""
                },
            );
            let source = Source::agent(agent, pid, &chat_id, None);
            AGENT_LOG.write(
                LogLevel::Info,
                "start",
                &source,
                Data::Text(started.trim_end().into()),
            );
            log_cli_version(agent);
        }
        // Until the turn is recorded below nothing else can stop the agent, so a failure before
        // then stops it here.
        let abandon = |child: &mut std::process::Child, error: Error| -> Result<(), Error> {
            let _ = child.kill();
            let _ = child.wait();
            Err(error)
        };
        let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
            return abandon(&mut child, "Agent output is unavailable".into());
        };
        let source = Source::agent(agent, pid, &chat_id, None);
        let stderr_tail = std::thread::spawn(move || read_stderr_tail(stderr, &source));
        let stdin: Stdin = Arc::new(Mutex::new(AgentStdin::take(&mut child, agent, &chat_id)));
        for line in &input {
            write_line(&stdin, line);
        }
        if provider::closes_input(agent) {
            stdin.locked().take();
        }

        let message = assistant_message();
        let cancelled = Arc::new(AtomicBool::new(false));
        let interrupts = Arc::<Interrupts>::default();
        let exited = Arc::new(AtomicBool::new(false));
        let pending = Pending::default();
        let native_turn = NativeTurn::default();
        let steers = Steers::default();
        let queue = Queue::default();
        let controls = Controls::default();
        let idle = Arc::new(AtomicBool::new(false));
        let alone = Arc::new(AtomicBool::new(false));
        let compacting = Arc::new(AtomicBool::new(false));
        let cancelling = Arc::new(AtomicBool::new(false));
        let compact_window = Arc::new(AtomicU64::new(compact_window));
        let live_mode = Arc::new(Mutex::new(mode));
        let stale = Arc::new(AtomicBool::new(false));
        let settings: Settings = Arc::new(Mutex::new(LiveSettings {
            model: model.clone(),
            effort: effort.clone(),
            ..LiveSettings::default()
        }));
        let wake = Wake::default();
        let turn = Turn {
            core: Arc::clone(core),
            chat_id: chat_id.clone(),
            message_id: message.id.clone(),
            active_message: Arc::new(Mutex::new(message.id.clone())),
            agent,
            cancelled: Arc::clone(&cancelled),
            cancel_gen: Arc::new(AtomicU64::new(0)),
            interrupts: Arc::clone(&interrupts),
            exited: Arc::clone(&exited),
            attribution: Arc::clone(&attribution),
            scope,
            stdin: Arc::clone(&stdin),
            pending: Arc::clone(&pending),
            native: Arc::clone(&native_turn),
            steers: Arc::clone(&steers),
            queue: Arc::clone(&queue),
            controls: Arc::clone(&controls),
            idle: Arc::clone(&idle),
            alone: Arc::clone(&alone),
            compacting: Arc::clone(&compacting),
            cancelling: Arc::clone(&cancelling),
            wake: wake.clone(),
            last_output: Arc::new(AtomicU64::new(now_ms())),
            calls_open: Arc::new(AtomicBool::new(false)),
            stalled: Arc::new(AtomicBool::new(false)),
            root,
            live_session_id: Arc::new(Mutex::new(session_id.clone())),
            session_id,
            model,
            vision_model,
            text,
            native_goal_objective,
            native_goal_paused,
            native_goal_question_resume,
            resumes,
            history: context,
            restoring: sends_context || point.is_some(),
            mode: Arc::clone(&live_mode),
            stale,
            effort,
            settings: Arc::clone(&settings),
            compact_window: Arc::clone(&compact_window),
            step_limit,
            token_limit,
            reply_idle_minutes,
            attachments,
            images,
            instructions,
            skills_dir,
            guarded,
            agents,
            hooks,
            dispatcher,
            user_env,
        };
        let stop = self.register(&turn, pid);
        let agent_note = crate::core::orchestration::turn::recovery::agent_note_entry(
            &turn.chat_id,
            pid,
            turn.scope.as_deref(),
        );
        let started = ChatEvent::MessageStarted { message };
        if let Err(e) = core.store.update_message_with_state(
            &turn.chat_id,
            &turn.message_id,
            crate::core::persistence::UnreadChange::Keep,
            agent_note
                .as_ref()
                .map_or(crate::core::persistence::StateChange::None, |(k, v)| {
                    crate::core::persistence::StateChange::Set(k, v)
                }),
            |t| crate::core::orchestration::output::stream::apply(t, &started),
        ) {
            log::warn!(error:% = e; "failed to save agent event: {{error}}");
        }
        // Stopped while it was starting, as by Stop or archiving the chat: it stops now it can.
        if stop {
            self.cancel(&turn.chat_id);
        }
        turn.emit(started);
        let watched = Watched {
            core: Arc::clone(core),
            chat_id: turn.chat_id.clone(),
            pid,
            scope: turn.scope.clone(),
            exited: Arc::clone(&turn.exited),
            idle: Arc::clone(&turn.idle),
            alone: Arc::clone(&turn.alone),
            pending: Arc::clone(&turn.pending),
            last_output: Arc::clone(&turn.last_output),
            agent: turn.agent,
            calls_open: Arc::clone(&turn.calls_open),
            stalled: Arc::clone(&turn.stalled),
        };
        std::thread::spawn(move || watch(&watched));
        std::thread::spawn(move || ingest(turn, child, stdout, stderr_tail));
        Ok(())
    }
}
