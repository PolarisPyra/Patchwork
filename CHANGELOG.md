# Changelog

All notable changes to Patchwork are documented here, for the people who use it.
Each release adds its notes at the top.

## [26.12.81] - 2026-12-28

<!-- Release notes generated using configuration in .github/release.yml at aca04ef84b8a3b1b2d2a86a1dd99bdb41e8a7cca -->

## What's Changed
### Other Changes
* fix: remove the blur over the Board's background by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/851
* fix: make copy and paste reliable on Linux by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/852
* fix: keep the tasks list and changed files when steering a reply by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/853
* fix: keep each chat's tasks list open or closed on its own by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/854
* feat: keep the task list open when its tasks are done by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/855
* feat: show thin scrollbars on the chat and the sidebar while scrolling by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/858
* fix: make the Source Control count bigger and centered by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/857
* fix: remove the blank row from the API model menu by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/859
* fix: call favorites Pin to top and give Make default its own icon by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/860
* fix: hold messages and steers while the agent compacts by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/861
* fix(dock): match dock header icons, hover highlight, and spacing to the title bar by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/863
* fix(sidebar): refine sidebar row height, indentation, and right gutter spacing by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/864
* fix(windows): make title bar dragging, double-click, snap, and caption buttons work natively by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/862
* fix(windows): use upstream GPUI title bar handling and remove custom Win32 chrome by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/865
* feat: add Linux aarch64 builds, harden remote SSH helpers, and polish UI by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/866
* fix(settings): remove paired device line from network rows by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/867
* feat(sidebar): tint chats icon green when a chat is ready by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/868
* feat(settings): replace tool step toggle with selectable step limits by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/869
* fix: improve OpenCode catalog and effort levels, Windows close/tray behavior, and custom API provider deletion by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/870
* fix: unify default model inheritance, align popup menus, and harden agent tools by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/871
* fix: block stopping chats and tasks while compacting context by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/872
* feat(updates): show release notes for nightly and preview builds by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/873
* feat(composer): rename granular toggle and dialog to Orchestration by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/874
* feat(ui): rename remaining granular labels to Orchestration by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/875
* fix: fold finished task list, block archiving working chats, align composer strip, and stop auto-opening orchestration by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/876
* perf: avoid cloning text-only conversation history on API requests by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/882
* perf: defer Source Control git refreshes while the panel is hidden by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/883
* perf: cache scheduled tasks and batch schedule database writes by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/885
* perf: scan Claude session transcripts from EOF when reading goal status by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/884
* perf: reduce allocations and streaming delta noise in agent logs by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/886
* fix: skip building remote push payloads after all clients disconnect by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/887
* perf: reuse saved context window and avoid upfront model probes on API turns by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/888
* perf: use live_messages index to avoid overflow scans during startup by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/892
* perf: deduplicate project git lookups and skip remote fetches on busy worktree polls by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/889
* perf: cache Codex and OpenCode model discovery with invalidation by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/893
* ci: skip nightly release builds when only docs, site, or unrelated workflows change by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/894
* perf: cache git executable lookup in patchwork-remote by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/891
* perf: avoid redundant redraws and disk scans in Chat Apps settings by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/890
* perf: avoid hydrating full chats on metadata-only reads and updates by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/895
* perf: batch SQLite queries in OpenCode and T3 importers by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/896
* perf: reduce background CLI model refreshes and skip them while away by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/897
* perf: skip redundant update polls on prerelease channels and ready updates by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/898
* perf: cache skill discovery and avoid cloning chats on tool permission checks by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/900
* perf: reuse decoded tool calls when opening a chat instead of rescanning messages by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/899
* perf: batch SQLite writes in client cache by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/909
* perf: fetch only kept messages by primary key when loading chats at startup by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/908
* perf: pause secondary SSH project polling while no reply runs in the project root by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/910
* perf: cache parsed chat drafts and batch draft saves into one transaction by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/911
* perf: skip redundant SQLite WAL commits and chat row writes by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/912
* perf: borrow settings on hot paths instead of cloning by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/913
* perf: avoid remaining unnecessary chat hydrations and whole-chat clones by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/914
* ci: build Nightly releases on a daily schedule instead of every merge to main by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/915
* perf: hydrate split panes off the UI thread and avoid metadata chat loads by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/916
* perf: skip redundant settings writes during project import and startup by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/917
* perf: avoid loading full chat transcripts when updating project granular settings by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/918
* perf: avoid unnecessary chat hydrations in gateway and agent tools by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/919
* perf: update only position for shifted messages in SQLite by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/920
* ci(release): expire staging workflow artifacts after 3 days by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/921
* feat(providers): add Strata local LLM support by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/922
* fix: separate API provider menu IDs by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/923
* fix: keep task history and progress when switching agents by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/924
* fix: upgrade zbus to clear CI advisory failure by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/925
* fix: clean up codebase slop and improve phone connection sync by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/926
* fix(desktop): keep window shadow non-interactive and corners rounded behind modals by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/927
* fix(canvas): use theme text color in Markdown viewer by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/928
* fix(windows): fix crashes opening folders, Codex Desktop updates, and filesystem edge cases by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/929
* fix(updates): keep Nightly, Preview, and Stable channels strictly isolated by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/930


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.79...26.12.81

## [26.12.79] - 2026-12-24

<!-- Release notes generated using configuration in .github/release.yml at cc63605d362d70031596ff2630e61211ef817fdf -->

## What's Changed
### Other Changes
* feat(chat, providers): improve Antigravity, local LLM, copy, diff, and composer reliability by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/832
* ci(release): keep the Nightly release updated and aligned with Stable and Preview by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/833
* fix(chat): fix queued message order, support queued attachments, and raise upload limit to 50 MB by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/834
* fix(ui): fix staggered text, restore crisp subpixel rendering, and align inline code baselines by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/835
* ci(release): add macOS clippy, manual Stable promotion, and signed checksums by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/836
* feat(voice): opt-in local voice setup with Pocket TTS, Kokoro v1.0, and Kroko STT by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/837
* fix(runtime): fix macOS clippy lint in process listing by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/838
* ci: run clippy-macos on weekly schedule and manual dispatch only by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/839
* perf: keep the app responsive while agents run by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/840
* fix(runtime): fix Windows clippy lint in agent process setup by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/841
* perf: faster startup and less work while idle or streaming by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/842
* feat: reorder API providers in Settings by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/845
* fix: stop defaulting to an API provider after it is removed by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/844
* feat: group API models by provider in the model picker by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/846
* fix: open the system folder picker to add a project by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/843
* fix: stop diffs drifting sideways when scrolling down by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/848
* fix: apply custom system prompts again by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/847
* ci: ship releases on a weekly preview train by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/849
* fix: make dialog titles and headings readable by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/850


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.77...26.12.79

## [26.12.77] - 2026-12-21

## What's Changed
* fix(ui): keep composer toolbar on one row at normal widths by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/830
* fix(composer): grey out send while a handoff is being generated by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/831


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.75...26.12.77

## [26.12.76] - 2026-12-21

## What's Changed
* fix(ui): keep composer toolbar on one row at normal widths (#830) (cefcc93b)

**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.75...26.12.76

## [26.12.75] - 2026-12-21

## What's Changed
* chore(deps): bump taiki-e/install-action from 2.91.1 to 2.91.3 in the actions group by @dependabot[bot] in https://github.com/PolarisPyra/Patchwork/pull/827
* chore(deps): bump the cargo-minor-patch group across 1 directory with 4 updates by @dependabot[bot] in https://github.com/PolarisPyra/Patchwork/pull/828
* ci: fix release channels, speed up builds, and add post-stable hotfixes by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/829


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.74...26.12.75

## [26.12.74] - 2026-12-21

## What's Changed
* fix(ui): keep panes, toolbars, dialogs and the narrow composer usable at every window size by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/826


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.73...26.12.74

## [26.12.73] - 2026-12-21

## What's Changed
* fix(composer): attach long pastes on Ctrl+Shift+V too, and raise the limit to 20,000 by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/824
* fix(usage): bring back the bar chart icon on the Usage button by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/823
* fix(goal): turn /goal off in Antigravity chats for now by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/825


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.72...26.12.73

## [26.12.72] - 2026-12-21

## What's Changed
* fix(chat): show Gemini's thoughts as its words between tool calls by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/821
* fix(usage): make the Usage button plain text again, without its caret by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/822


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.71...26.12.72

## [26.12.71] - 2026-12-21

## What's Changed
* fix(sidebar): let a working task be reordered within its own list by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/820
* fix(chat): show the handoff brief a sent message brought a chat in with by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/819


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.70...26.12.71

## [26.12.70] - 2026-12-21

## What's Changed
* fix(release): run the publish job only for a release, not a preview or nightly by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/814
* fix(android): a lighter New chat button and a line above the menu footer by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/818
* fix(usage): open the popover at once on known numbers, and keep its times current by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/815
* fix(composer): stop a running reply only on a second Escape by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/816
* fix(chat): highlight a folded step strip only over its caret and label by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/817


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.69...26.12.70

## [26.12.69] - 2026-12-21

## What's Changed
* fix(antigravity): only ask agy for usage once it is signed in by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/781
* fix(android): dismiss a text selection when tapping outside it by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/782
* fix(webview): enable raw-window-handle std so the crate builds alone by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/783
* chore: remove all tests and add the no-tests rule by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/784
* feat(ui): move to upstream gpui 0.3 and Quilt, and redesign the tab bar by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/785
* fix(desktop): stabilize tab markers and reorder tasks in both directions by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/786
* feat(agent): make remote reply idle timeouts optional by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/787
* fix(settings): align choices and keep theme controls on one row by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/788
* fix(search): use theme colors for command palette results and input by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/789
* fix(desktop): restore native window edge and corner resizing by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/790
* fix(ci): satisfy rustfmt and clippy on main by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/791
* fix: sync composer drafts with the phone, one-press updates and phone send fixes by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/792
* fix: run goals unattended, cut memory, settings field polish by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/793
* fix(title-bar): keep a fixed slot for the update button so icons stay put by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/794
* chore: keep the ICM docs out of git by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/795
* chore: ignore every top-level _ folder by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/796
* chore: move release scripts to .github/scripts and font licenses to assets by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/797
* fix(title-bar): show a hover fill behind the inbox, help and update buttons by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/798
* fix(title-bar): move the update button to the right of the inbox and help buttons by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/799
* fix(android): keep the chat pinned while the composer opens by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/800
* fix(title-bar): drop the empty update slot when no update is out by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/801
* fix(chat): show an agent's send_message_to_user call as reply text for every provider by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/802
* fix(sidebar): keep a chat row's actions menu open, and draw its button as bold dots with no fill by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/803
* fix(chat): show a brought-in chat as an inline chip, and run a slash command typed anywhere in a message by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/804
* fix(sidebar): draw a chat row's archive button with no fill by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/805
* fix(chat): write dropped and picked files and folders inline as icon and name by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/806
* fix(title-bar): draw the bell, help and update buttons as Lumina does by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/807
* fix(spinner): keep the turning arc's edges out of sight by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/808
* fix(title-bar): keep the update button in place when a download starts by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/810
* perf(activity-bar): draw only the clicked icon on each frame of its motion by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/809
* feat(chat, settings): send a written brief for each #chat, and give Terminal and Models their own pages by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/811
* feat(chat): fold tools and thoughts into one quiet strip between the prose by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/812
* feat(android): pick the update channel in Settings by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/813


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.68...26.12.69

## [26.12.68] - 2026-12-18

## What's Changed
* feat(updates): download updates only when asked by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/780


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.67...26.12.68

## [26.12.67] - 2026-12-18

## What's Changed
* fix(ci): retain history for stable release fast-forwards by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/770
* ci(release): promote nightly to stable by tag and add hotfix branches by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/771
* fix(release): set every workspace crate's version in Cargo.lock by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/772
* fix(settings): space dropdown rows apart and drop the update-channel focus ring by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/773
* ci(release): number nightlies as semver prereleases of the next release by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/774
* feat(release): add a Preview channel and weekly Stable releases by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/775
* fix(updates): fetch SSH host helpers on Preview and Nightly builds by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/776
* fix(updates): keep every nightly's SSH host helpers by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/777
* feat(release): add preview notes and a withdraw mode by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/778
* test(release): use a real nightly version in the standalone update test by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/779


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.66...26.12.67

## [26.12.66] - 2026-12-17

## What's Changed
* fix(desktop): use the official GPUI on every platform, add a Windows MSI, and animate the Board backdrop by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/758
* fix(windows): tell a laptop from a desktop without starting PowerShell by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/759
* refactor(ui): move the design tokens into Quilt's quilt-swatch crate by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/760
* fix(windows): start every child process without a console window by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/761
* refactor(ui): add Quilt's quilt-seam and quilt crates and move buttons onto quilt::Button by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/762
* fix(windows): end child processes with the app, read the clipboard in-process, and sign helpers in latest.json by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/763
* perf(ui): paint the Board backdrop's kept picture between its changes by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/764
* ci: lint the workspace on Windows too by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/765
* perf(app): measure frame pacing from inside the app by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/766
* docs: lay the repo out for agents (Interpretable Context Methodology) by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/767
* fix(tools): make the moved scripts executable again by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/768
* fix(desktop): prevent first-send crashes and add stable and nightly updates by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/769


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.65...26.12.66

## [26.12.65] - 2026-12-17

## What's Changed
* Add categorized Patchwork tool reference by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/754
* perf(desktop): reduce redraw work and retained text and align message typography by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/757
* perf(browser): reduce frame buffering and capture overhead by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/755
* perf(chats): reduce memory use when loading chats and resuming sessions by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/756


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.64...26.12.65

## [26.12.64] - 2026-12-17

## What's Changed
* feat: embed native browser previews and connect agent tools to chat by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/753


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.63...26.12.64

## [26.12.63] - 2026-12-16

## What's Changed
* chore(deps): bump the cargo-minor-patch group across 1 directory with 10 updates by @dependabot[bot] in https://github.com/PolarisPyra/Patchwork/pull/748
* chore(deps): bump gradle-wrapper from 9.9.3 to 9.9.4 in /apps/android in the gradle group by @dependabot[bot] in https://github.com/PolarisPyra/Patchwork/pull/725
* chore(deps): bump the actions group across 1 directory with 4 updates by @dependabot[bot] in https://github.com/PolarisPyra/Patchwork/pull/724
* feat: open chat files in canvas and edit Markdown by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/751
* fix: isolate title bar clicks and center the About dialog by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/752


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.62...26.12.63

## [26.12.62] - 2026-12-16

## What's Changed
* feat(linux): add signed standalone updates, rollback and distribution packages by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/749
* fix(release): run Minisign tests on Noble and retry Gradle resolution failures by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/750


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.61...26.12.62

## [26.12.61] - 2026-12-16

## What's Changed
* feat(app): stay resident with a tray icon, hand relaunches to the running window by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/743
* chore: ignore Python bytecode caches by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/744
* fix(ui): let toasts with actions fade on their own by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/746
* fix(ui): place button tooltips below the button by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/747
* feat(voice): run live voice and dictation in the composer by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/745


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.60...26.12.61

## [26.12.60] - 2026-12-15

## What's Changed
* fix(site): link preview matches the new hero by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/733
* fix(site): give each link preview image its own address by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/734
* fix(storage): stop rewriting whole chats to disk as they grow by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/735
* feat(claude): let Claude Code run its own goals by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/736
* fix(ui): show scrollbars only while scrolling and keep them off content by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/737
* fix(ui): remove tooltips outside the composer by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/738
* fix(settings): stop offering AGENTS.md and CLAUDE.md in project files by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/739
* docs: add the app's design rules to AGENTS.md by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/740
* feat(board): plan, group and run tasks on a Board page by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/741


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.59...26.12.60

## [26.12.59] - 2026-12-14

## What's Changed
* fix(site): link preview card shows the current hero by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/730
* fix: remove Persistent from Codex effort choices by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/731
* feat: simplify the chat tab context menu by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/732


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.58...26.12.59

## [26.12.58] - 2026-12-14

## What's Changed
* fix(codex): respect a workspace that requires auto-review of approvals by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/728
* fix(desktop): bare title bar and Settings icons, white while open by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/729


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.57...26.12.58

## [26.12.57] - 2026-12-14

## What's Changed
* fix(android): load usage on pairing and skip reloads within a minute by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/723
* feat(projects): initialize a new folder from the Add a project dialog by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/722
* feat(usage): follow CLI account switches without a restart by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/721
* chore(deps): move to gpui-kit 1.0 and drop gpui-kit-phosphor by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/720
* ci: build with Rust 1.100.1 to match rust-toolchain.toml by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/727


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.56...26.12.57

## [26.12.56] - 2026-12-14

## What's Changed
* fix(updates): drop the update toast now that the title bar has an update button by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/718
* fix(desktop): round the window corners, close button included by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/717


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.55...26.12.56

## [26.12.55] - 2026-12-14

## What's Changed
* fix(sidebar): remove needs-attention button next to search by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/716
* feat(ui): pan, zoom out and reset in image preview by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/715
* fix(desktop): drop version from title bar, add separator, bell inbox icon by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/714


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.54...26.12.55

## [26.12.54] - 2026-12-14

## What's Changed
* fix(chat): end a stopped turn as soon as the agent finishes by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/710
* fix(sidebar): shimmer working task titles again by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/713
* feat(desktop): draw our own title bar with inbox, help and update buttons by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/712
* feat(ui): full-window image preview with zoom, save and open by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/711


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.53...26.12.54

## [26.12.53] - 2026-12-13

## What's Changed
* fix(updates): poll a release tag file on the website instead of GitHub by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/709


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.52...26.12.53

## [26.12.52] - 2026-12-13

## What's Changed
* feat(models): refresh agent model lists in the background by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/706
* fix(ui): right-align menu item details by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/707
* fix(updates): inline update action, quieter installs, instant update notices by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/708


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.51...26.12.52

## [26.12.51] - 2026-12-13

## What's Changed
* fix(android): prevent a grey screen on relaunch by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/703
* fix(chat): wait for edits before sending queued messages by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/704
* feat(site): redesign the Patchwork website around the interactive cube by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/705


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.50...26.12.51

## [26.12.50] - 2026-12-13

## What's Changed
* feat(android): add live voice orb overlay and single-line placeholder by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/700
* feat(desktop): add live voice orb overlay, reply read-aloud, and composer refinements by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/701
* fix(ui): use pointer cursor on toast close buttons and clickable controls by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/702


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.49...26.12.50

## [26.12.49] - 2026-12-13

## What's Changed
* fix(android): align composer controls with space-between by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/698
* feat(android): show clickable sent image thumbnails and previews by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/699


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.48...26.12.49

## [26.12.48] - 2026-12-13

## What's Changed
* feat(composer): expand the writing area and quiet the controls by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/613
* fix(editor): protect IME composition and support plain text paste by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/614
* feat(models): surface recent models and context capacities by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/615
* perf(composer): prepare file mentions outside the render path by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/616
* perf(composer): stop prompt recall at the selected message by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/617
* refactor(client): share draft submission intent across desktop and Android by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/618
* feat(search): match project names, shortcuts and task status by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/619
* chore(dx): support focused package checks in the development script by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/620
* feat(chat): preview images before and after sending by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/621
* docs(composer): map the desktop and mobile submission paths by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/622
* feat(composer): style Markdown and continue lists on Shift+Enter by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/623
* feat(composer): find actions by description and open access or role menus by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/624
* feat(composer): save and reuse prompts locally by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/625
* feat(drafts): preserve cursor, selection and undo history between chats by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/626
* feat(composer): show whether Enter will queue or steer by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/627
* feat(voice): dictate an editable draft without sending by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/628
* fix(composer): distinguish unknown context usage from zero by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/629
* style(interface): use native typography for the default UI by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/630
* fix(sidebar): retain favorites when filtering tasks needing attention by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/631
* feat(orchestrator): prioritize blocked requests and clear completed work by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/632
* feat(chat): quote selected transcript text into the composer by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/633
* feat(chat): jump between your messages from the keyboard by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/634
* feat(chat): show the current operation in a running reply by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/635
* feat(chat): add reply code blocks to the pane draft by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/636
* feat(chat): inspect and save fenced code in a searchable viewer by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/637
* feat(review): remember side-by-side or unified diff layout by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/638
* feat(review): navigate between changed files in the canvas by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/639
* feat(review): track reviewed files in Source Control by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/640
* feat(git): search commit history by message or author by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/641
* feat(worktrees): preview and select folders before cleanup by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/642
* feat(terminal): add selected output to the current draft by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/643
* feat(terminal): rename sessions from tabs or the terminal chooser by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/644
* feat(search): jump directly to settings and shortcut editors by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/645
* feat(search): find and open files in the active worktree by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/646
* feat(panes): resize the focused split from keyboard actions by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/647
* feat(settings): find preferences by familiar terms and synonyms by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/648
* feat(themes): flag low contrast in inputs, messages and links by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/649
* feat(onboarding): offer sign-in commands for installed agents by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/650
* fix(approvals): keep persistent rules explicit for each request by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/651
* feat(notifications): control desktop preview privacy by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/652
* fix(usage): distinguish unpriced tokens from zero cost by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/653
* feat(agents): review child chats alongside their parent by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/654
* feat(schedules): duplicate tasks into paused drafts by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/655
* feat(schedules): preview the next local run and validate timing by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/656
* feat(schedules): inspect recent runs and open linked chats by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/657
* feat(skills): show source folders and name conflicts in Settings by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/658
* feat(mcp): search server sources and copy redacted diagnostics by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/659
* feat(settings): add application health view and redacted diagnostics copy by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/660
* feat(chat): classify reply errors with targeted recovery actions by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/661
* perf(cache): bound decoded logo and transcript caches with lru by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/662
* fix(a11y): respect reduced motion in transcript and settings transitions by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/663
* feat(composer): add Prompt Studio template dialog with variable substitution by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/665
* feat(settings): scan and open project knowledge files from Settings -> Projects by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/666
* feat(chat): record fork lineage and add branch switcher to chat header by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/667
* feat(chat): add task activity timeline dialog with turn jump and Markdown export by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/668
* feat(git): add non-destructive named workspace snapshots in Source Control by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/669
* feat(orchestrator): add Ready for review section for completed tasks with file changes by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/670
* feat(context): add files and diffs to active draft from Canvas and Source Control by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/672
* refactor(providers): use similar for edit line diff counts by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/676
* refactor(providers): use toml_edit for Codex config serialization by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/677
* chore(dx): add root justfile for common workspace tasks by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/680
* refactor(composer): share chat context formatting and draft joining in patchwork-domain by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/682
* docs(architecture): document state ownership and add contributor guides by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/683
* feat(tabs): add tab pinning, middle-click close, and reopen closed tab menu item by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/689
* feat(chat): add Markdown transcript copy and Command Palette export actions by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/691
* fix(android): prevent composer controls from overflowing on narrow screens by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/696
* feat(android): preserve drafts per chat and refine composer ergonomics by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/664
* feat(workflows): add reusable multi-step workflow templates and launcher dialog by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/671
* feat(orchestrator): add configurable Command Center overview sections by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/675
* chore(services): instrument core service boundaries with tracing spans by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/678
* refactor(composer): replace hardcoded composer radii and line heights with UI tokens by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/681
* feat(drafts): persist chat drafts across restarts and show Draft indicator in sidebar by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/690
* fix(approvals): guard approval and prompt actions against accidental composer keystrokes by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/694
* feat(workspace): add ToggleFocusMode action to hide and restore chrome panels by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/674
* chore(deps): centralize Android workspace dependencies and drop unused mimalloc by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/679
* feat(composer): add local credential detection, redaction, and paste as code block by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/686
* feat(chat): add structured task handoff brief generator and dialog by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/673
* feat(composer): add width, density preferences, and long-draft word counter by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/687
* feat(chat): add Compact tool activity setting and toggle for transcript tool groups by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/693
* feat(composer): add searchable prompt history dialog by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/684
* feat(models): add searchable cross-provider model switcher dialog by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/685
* feat(orchestrator): add unified Attention Inbox dialog with inline approval actions by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/688
* feat(chat): add Conversation Outline dialog for jumping to prompts, changes, and errors by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/692
* feat(git): add searchable quick Git branch switcher dialog by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/695
* fix(ci): reset incomplete sherpa-onnx prebuilt cache in release builds by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/697


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.47...26.12.48

## [26.12.47] - 2026-12-12

## What's Changed
* feat(voice): add offline voice mode on desktop and Android by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/610
* chore(deps): ignore the remaining zip advisories in the sherpa-onnx build by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/611
* fix(windows): link the static CRT so sherpa-onnx links on Windows by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/612


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.46...26.12.47

## [26.12.46] - 2026-12-11

## What's Changed
* feat(sidebar): add a collapse-all button to the projects header by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/609


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.45...26.12.46

## [26.12.45] - 2026-12-10

## What's Changed
* feat(sidebar): drag projects to reorder them and light rows on hover by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/606
* feat(chat): add a setting to keep the task list open by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/607
* feat(canvas): open and watch files outside the project by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/608
* refactor: remove all unsafe code by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/605


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.44...26.12.45

## [26.12.44] - 2026-12-10

## What's Changed
* fix(git): default tasks to project folders and explain merge failures by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/601
* feat(chat): open subagents in tabs and split chats across projects by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/603
* fix(sidebar): restore row spacing and clickable category headers by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/602
* feat(agents): allow concurrent agents in the same folder by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/604


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.43...26.12.44

## [26.12.43] - 2026-12-09

## What's Changed
* fix(chat): queue goal commands during active turns by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/600


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.42...26.12.43

## [26.12.42] - 2026-12-09

## What's Changed
* feat(sidebar): improve chat and project management by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/597
* feat(chat): switch Claude model during a reply by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/596
* fix(chat): preserve fallback chat titles by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/598
* fix(sidebar): align project chevrons with section headers by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/599


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.41...26.12.42

## [26.12.41] - 2026-12-09

## What's Changed
* feat: mark where a chat's model or effort changed in the transcript by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/595


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.40...26.12.41

## [26.12.40] - 2026-12-09

## What's Changed
* fix: keep saved efforts per model and set the default model from any chat by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/594


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.39...26.12.40

## [26.12.39] - 2026-12-09

## What's Changed
* fix: apply a model's default effort when it is picked again by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/592
* feat: effort picker on Android and a global default model synced with the phone by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/593


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.38...26.12.39

## [26.12.38] - 2026-12-09

## What's Changed
* fix: paint the turn rail preview over the composer by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/589
* feat: save a default reasoning effort per model by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/591
* feat: use regular Phosphor icons for the desktop composer's send and stop buttons by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/590


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.37...26.12.38

## [26.12.37] - 2026-12-08

## What's Changed
* feat(android): slim the composer buttons and use regular Phosphor icons by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/588


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.36...26.12.37

## [26.12.36] - 2026-12-07

## What's Changed
* fix: reload skills when they are installed by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/586
* feat(android): polish the screens, redesign Settings and tighten the menu by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/587


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.35...26.12.36

## [26.12.35] - 2026-12-07

## What's Changed
* fix(deps): update serde_json to 1.0.157 for RUSTSEC-2026-0649 and RUSTSEC-2026-0650 by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/583
* chore(deps): bump polling from 3.11.0 to 3.12.0 in the cargo-minor-patch group by @dependabot[bot] in https://github.com/PolarisPyra/Patchwork/pull/584
* feat(android): tidy the update buttons and drop the composer's folder chip by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/585


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.34...26.12.35

## [26.12.34] - 2026-12-07

## What's Changed
* refactor: slim the workspace and remove the sandbox and screen capture by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/582


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.33...26.12.34

## [26.12.33] - 2026-12-07

## What's Changed
* feat(android): start tasks directly in projects and folders by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/581


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.32...26.12.33

## [26.12.32] - 2026-12-07

## What's Changed
* feat: start and move tasks directly into project folders by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/580


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.31...26.12.32

## [26.12.31] - 2026-12-07

## What's Changed
* fix: use the small bold + on sidebar new-task buttons by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/579


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.30...26.12.31

## [26.12.30] - 2026-12-07

## What's Changed
* chore(deps): bump notify from 8.2.0 to 8.2.2 in the cargo-minor-patch group by @dependabot[bot] in https://github.com/PolarisPyra/Patchwork/pull/559
* fix: match the CHATS + to the sidebar row buttons by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/578


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.29...26.12.30

## [26.12.29] - 2026-12-07

## What's Changed
* fix: list new API providers in model pickers without a restart by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/576
* fix: align the sidebar project + and keep it visible by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/577


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.28...26.12.29

## [26.12.28] - 2026-12-07

## What's Changed
* feat: status on sidebar titles, native Android dialogs, selection and Markdown by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/575


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.27...26.12.28

## [26.12.27] - 2026-12-06

## What's Changed
* docs: allow motion that explains a change in AGENTS.md by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/573
* feat(android): motion, working haptics and list polish by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/574


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.26...26.12.27

## [26.12.26] - 2026-12-06

## What's Changed
* feat(android): select chats and projects in the side menu, remove projects, pin chats by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/572


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.25...26.12.26

## [26.12.25] - 2026-12-06

## What's Changed
* fix(android): drop the working strip and put the goal icon by the time by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/571
* feat(android): select chats to archive or delete together by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/570


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.24...26.12.25

## [26.12.24] - 2026-12-06

## What's Changed
* perf(loom): recompute event masks only for nodes whose handlers changed by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/565
* perf(client): batch queued remote calls into one socket flush by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/566
* fix(desktop): tidy settings and sidebar chrome, add keyboard control to archived chats by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/567
* fix(permissions): harden command parsing, path and MCP tool matching by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/568
* feat(approvals): sync and expire approvals across devices, update Android approvals and chat by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/569


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.23...26.12.24

## [26.12.23] - 2026-12-06

## What's Changed
* feat(android): color sigil chips like desktop by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/562
* feat(android): swipe right to go back by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/563
* feat(android): revamp Settings and standardize the copied toast by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/564


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.22...26.12.23

## [26.12.22] - 2026-12-06

## What's Changed
* fix(goals): decide goals by review, not a GOAL MET line by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/560
* feat(android): offer /goal, border a running goal, and add a Usage screen by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/561


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.21...26.12.22

## [26.12.21] - 2026-12-06

## What's Changed
* ci: cache the Linux packages and run CI on pushes to main by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/549
* ci: speed up CI/CD pipelines, fix cache eviction, and harden workflows by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/551
* chore(deps): bump the actions group with 2 updates by @dependabot[bot] in https://github.com/PolarisPyra/Patchwork/pull/552
* chore(deps): bump the cargo-minor-patch group with 12 updates by @dependabot[bot] in https://github.com/PolarisPyra/Patchwork/pull/553
* ci: fix dependabot config and prune setup-java caches by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/558

## New Contributors
* @dependabot[bot] made their first contribution in https://github.com/PolarisPyra/Patchwork/pull/552

**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.20...26.12.21

## [26.12.20] - 2026-12-06

## What's Changed
* refactor(client): move per-feature operations into ops/ by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/528
* feat(client): keep chats, projects and recent messages in a disk cache by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/529
* feat(chat): tasks in the composer's workspace row, kept across restarts by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/531
* fix(chat): show the goal border and Stop only while the goal runs by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/532
* feat(android): copy diagnostics and frame times from Settings by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/530
* refactor(android): fold the mobile_* crates into patchwork-mobile by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/533
* feat(android): keep a crash log on the phone by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/534
* refactor(android): rename src to guest and java to host by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/535
* build(android): build the APK with Gradle by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/536
* refactor(android): port the host to Kotlin by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/537
* feat(android): open the cached chats when launched offline by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/538
* build(android): shrink the release APK with R8 and target SDK 36 by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/539
* ci(android): compile the Kotlin host through R8 on every PR by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/540
* refactor(android): give every screen its own folder by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/541
* test(android): add test ids and an adb UI test by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/542
* feat(android): keep long chats to a window of three pages by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/543
* test: remove every test and stop writing them by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/546
* feat(sidebar): brighten a project's name on hover instead of filling its row by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/547
* feat(chat): list queued messages above the composer and edit them in place by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/548


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.19...26.12.20

## [26.12.19] - 2026-12-05

## What's Changed
* test(client): cover a repeated or restarted push number by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/522
* feat(android): check the frame contract on both sides, and page long chats by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/521
* fix(mobile): start chat rows with the title by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/524
* feat(sidebar): show when a chat last had a message by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/523
* feat(chat): list queued messages from a button in the composer by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/526
* feat(chat): resume when usage is back, and put Retry under the error by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/525
* feat(goals): review a goal when the agent goes idle, and stop it from the composer by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/527


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.18...26.12.19

## [26.12.18] - 2026-12-05

## What's Changed
* chore(sidebar): drop the # before chat names by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/517
* fix(chat): stop resuming chats by themselves when a usage limit resets by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/515
* feat(codex): use Codex's own goals, and keep non-blocking questions open by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/520
* fix(markdown): align inline chips without a baseline offset by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/518
* feat(chat): border the composer while a goal is open by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/519
* fix(chat): animate new messages only while they arrive by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/516


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.17...26.12.18

## [26.12.17] - 2026-12-05

## What's Changed
* fix(chat): keep the turn rail centered in the window by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/511
* fix(usage): read Claude limits after the sign-in expires, and stop calling missing limits a failure by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/509
* feat(android): native Android views on Loom, and remove iOS and web by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/514
* fix(mobile): space after # in chat names, and "Patchwork for PC" by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/513
* feat(settings): copy the version info from Settings, Updates by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/510
* feat(sidebar): mark unread replies, keyboard navigation, and fewer redraws by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/512


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.16...26.12.17

## [26.12.16] - 2026-12-04

## What's Changed
* feat(mobile): pick chats with # in the composer and open them from messages by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/507
* feat(mobile): update Patchwork on the computer from the phone by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/505
* fix(settings): connect agents the user signs in to after setup by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/508
* fix(android): pick a keyboard suggestion with one space press by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/504
* feat(chat): switch provider in the middle of a chat by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/506


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.15...26.12.16

## [26.12.15] - 2026-12-04

## What's Changed
* feat(desktop): drop files anywhere on the chat to attach them by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/500
* fix(desktop): put the sidebar's # right before the chat title by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/502
* fix(claude): reuse the prompt cache across turns by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/498
* feat(desktop): give each sigil its own chip color and open # chats from messages by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/499
* feat(harness): run the model's scripts in a code mode sandbox by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/497
* feat(desktop): remove the Continue in terminal header button by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/501
* fix(ui): show the pointing hand on every enabled button by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/503


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.14...26.12.15

## [26.12.14] - 2026-12-04

## What's Changed
* fix(android): follow the keyboard and system insets by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/492
* feat(mobile): tidy the drawer and chat screen by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/494
* feat(desktop): tidy the sidebar rows and reply headings by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/493
* feat: bring another chat into a message with # by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/495
* feat(desktop): hand off a task to another agent when its usage limit runs out by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/496


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.13...26.12.14

## [26.12.13] - 2026-12-04

## What's Changed
* refactor: replace agents with single chats by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/491


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.12...26.12.13

## [26.12.12] - 2026-12-04

## What's Changed
* fix(mobile): drop the Other chats group and space the menu's rows by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/485
* fix(client): place a late message by its time, not last by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/487
* fix(mobile): bring the composer placeholder closer to the provider icon by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/486
* fix(mobile): list every chat of a project or agent in the menu by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/489
* fix(android): keep the keyboard down until a field is tapped by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/488
* feat(mobile): hold an agent to delete it, and archive its conversations by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/490


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.11...26.12.12

## [26.12.11] - 2026-12-04

## What's Changed
* refactor: restructure the codebase, improve sync and regroup the sidebars by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/484


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.10...26.12.11

## [26.12.10] - 2026-12-02

## What's Changed
* feat(desktop): fold runs of tool calls into a strip like mobile by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/477
* feat(mobile): tap the working banner to list what is running by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/478
* docs(agents): split agent rules into root, UI, and git-sync docs by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/479
* feat(mobile): native-feel gestures and turn rail teardrop by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/483
* feat(markdown): file tree header, icons and collapse all by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/481
* refactor(core): move MCP out of provider into its own module by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/480
* feat(desktop): animate queued messages and rework agent questions by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/482


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.9...26.12.10

## [26.12.9] - 2026-12-02

## What's Changed
* feat(mobile): add an edit button to queued messages by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/475
* fix(agents): CLI updates follow how each CLI was installed by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/473
* feat(mobile): show the agent's task list above the composer by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/474
* fix(agents): installing or updating a CLI takes effect without restarting by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/476


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.8...26.12.9

## [26.12.8] - 2026-12-02

## What's Changed
* docs(agents): reorganize AGENTS.md and add code and UI rules by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/472
* Redesign desktop agent questions as a docked sheet by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/468
* Dock mobile working bar and queued messages above composer by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/469
* Enlarge and center desktop stop icons by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/471
* Show active reply status inside the desktop tasks chip by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/470


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.7...26.12.8

## [26.12.7] - 2026-12-01

## What's Changed
* Add protocol capability versioning, feature bitmasks, and mobile settings UX by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/465
* Fix mobile button tap responsiveness and add sidebar pull-to-refresh by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/466
* Add mobile usage icon and desktop-style usage limits popup by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/467


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.6...26.12.7

## [26.12.6] - 2026-12-01

## What's Changed
* fix(antigravity): align integration with Google Antigravity terms by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/464


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.5...26.12.6

## [26.12.5] - 2026-12-01

## What's Changed
* feat(android): send only to a Patchwork of the app's own version by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/462
* feat(android): download and install updates from Settings by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/463


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.4...26.12.5

## [26.12.4] - 2026-12-01

## What's Changed
* ci(linux): pin the AppImage runtime so packaging does not download it each build by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/459
* ci(release): skip the notes upload in the run the release tag starts by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/460
* feat(android): swipe the open menu leftward to shut it by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/461


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.3...26.12.4

## [26.12.3] - 2026-12-01

## What's Changed
* fix(release): list the Android APK in latest.json so the app's update check finds it by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/454
* fix(sidebar): no Open folder button under an empty Projects list by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/455
* fix(android): light taps and holds register; a tap stops a fling instead of being lost by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/456
* ci(release): retry the Mac packaging and re-run a Mac job the runner failed by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/457
* ci(release): push the release tag with the deploy key so a commit that changes a workflow can be released by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/458


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.2...26.12.3

## [26.12.2] - 2026-12-01

## What's Changed
* site: social card shows the current homepage by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/450
* fix(sidebar): no New agent button under an empty Agents list; the heading's + adds one by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/451
* fix(claude): Sign in opens Claude's sign-in on Windows by @RithiumIsTaken in https://github.com/PolarisPyra/Patchwork/pull/452
* feat(android): Claude-style menu and settings, hold menus, device details and unpair from both ends by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/453


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.1...26.12.2

## [26.12.1] - 2026-12-01

## What's Changed
* feat(claude): several Claude accounts, shared chats, and Claude Desktop windows by @RithiumIsTaken in https://github.com/PolarisPyra/Patchwork/pull/447
* ci(release): size the macOS disk image so hdiutil does not run out of room by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/448
* feat(android): Claude-style composer, queue and steer, attachments, voice and turn rail linger by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/449

## New Contributors
* @RithiumIsTaken made their first contribution in https://github.com/PolarisPyra/Patchwork/pull/447

**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.12.0...26.12.1

## [26.12.0] - 2026-12-01

## What's Changed
* site: plainer design, the Android app, and screenshots of the current app by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/441
* fix(projects): typed and pasted paths open in Add a project by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/443
* feat(android): projects, QR pairing, turn rail and settings in the phone app by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/445
* feat(chat): background commands show in the composer, and sending no longer waits for them by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/444
* build: fewer dependencies and a smaller release binary by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/442
* ci: lint the Android app and build its APK in releases by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/446


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.184...26.12.0

## [26.11.184] - 2026-11-30

## What's Changed
* docs(agents): Running things describes the Rust dev build by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/439
* fix(chat): copied chat text is plain text, through gpui-kit's selection by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/440


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.183...26.11.184

## [26.11.183] - 2026-11-30

## What's Changed
* fix(claude): Code Mode turns on when its variable is set on the Details page by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/438


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.182...26.11.183

## [26.11.182] - 2026-11-30

## What's Changed
* fix(ui): Agent CLIs comes first on the Notifications page by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/435
* perf(settings): scrolling a settings page redraws only that page by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/432
* fix(ui): a settings alert's icon lines up with its text by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/436
* fix(ui): provider rows show one action, the rest in a menu by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/434
* fix(usage): Antigravity's 5-hour limit reads "Session (5h)" and comes first by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/437
* feat(settings): environment variables for the Claude, Codex and OpenCode CLIs by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/433


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.181...26.11.182

## [26.11.181] - 2026-11-30

## What's Changed
* fix(ui): labelled buttons and badges are medium, provider rows line up by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/431


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.180...26.11.181

## [26.11.180] - 2026-11-30

## What's Changed
* fix(ui): every search field matches the MCP search by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/428
* fix(ui): sidebar search answers like a field, not a blue button by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/429
* fix(ui): command palette keeps its rounded corners by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/430


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.179...26.11.180

## [26.11.179] - 2026-11-30

## What's Changed
* fix(ui): pointer cursor on clickable sidebar rows and tabs by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/426
* feat(ui): gpui-kit chat bubbles and a simpler agent page by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/427
* feat(mcp): share skills and MCP servers with Claude Code and Codex by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/425


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.178...26.11.179

## [26.11.178] - 2026-11-29

## What's Changed
* fix(chat): keep Resume after a usage-limit error by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/421
* feat(ui): blue resize edges and slimmer scrollbars by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/423
* fix(chat): stop the turn rail flickering at the end of a chat by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/422
* feat(ui): context menus, empty states and rounded rows by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/424


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.177...26.11.178

## [26.11.177] - 2026-11-29

## What's Changed
* fix(settings): round the page list's corners to the popup's by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/420


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.176...26.11.177

## [26.11.176] - 2026-11-29

## What's Changed
* refactor(ui): move the remaining custom UI onto gpui-kit by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/419


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.175...26.11.176

## [26.11.175] - 2026-11-29

## What's Changed
* fix(chat): background commands start flush with the reply by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/418


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.174...26.11.175

## [26.11.174] - 2026-11-29

## What's Changed
* feat(ui): buttons show the pointing hand on hover by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/415
* fix(chat): tabs show more of their title by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/417
* fix(updates): a larger Restart, a narrower toast, the icon in line by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/416


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.173...26.11.174

## [26.11.173] - 2026-11-29

## What's Changed
* chore: remove the pre-push hook by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/414
* fix(chat): cards over the composer are centred with it, commands line up with replies by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/413


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.172...26.11.173

## [26.11.172] - 2026-11-29

## What's Changed
* docs(agents): sync local main as soon as PRs merge by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/410
* fix(usage): the usage popover opens centred over the sidebar, with more room above its button by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/411
* perf(chat): reply file buttons no longer copy their message on every frame by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/412


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.171...26.11.172

## [26.11.171] - 2026-11-29

## What's Changed
* feat(sidebar): delete every archived agent from the Agents header by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/406
* docs(agents): sync local main once shipped PRs merge by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/408
* fix(canvas): tab counts sit inside the pill, and the tabs no longer clip as they switch by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/407
* feat(chat): no sending while a background command runs by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/409


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.170...26.11.171

## [26.11.170] - 2026-11-29

## What's Changed
* fix(chat): long words no longer overflow user messages and questions by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/403
* fix(settings): wider page list, scrollbar clear of rows, steady icon colour by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/405
* feat(chat): stop a background task from its row by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/402
* fix(ui): design pass on spacing, type, contrast, errors and kit overlays by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/404


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.169...26.11.170

## [26.11.169] - 2026-11-29

## What's Changed
* fix(settings): release notes no longer slide under their accordion title by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/399
* feat(chat): draw trees in replies as gpui-kit's tree by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/400
* fix(ui): bring back Patchwork's ring spinner as a gpui-kit-style component by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/401


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.168...26.11.169

## [26.11.168] - 2026-11-29

## What's Changed
* perf(chat): open long chats without stalling the UI by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/398


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.167...26.11.168

## [26.11.167] - 2026-11-29

## What's Changed
* refactor(ui): build the desktop UI from gpui-kit's components and dock by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/397


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.166...26.11.167

## [26.11.166] - 2026-11-28

## What's Changed
* fix(ui): use gpui-kit's Clipboard for copy buttons and show the pointer on clickable controls by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/395
* refactor(desktop): rename the wiring folder to screens by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/396


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.165...26.11.166

## [26.11.165] - 2026-11-28

## What's Changed
* fix(chat): open files a reply links in the file panel by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/394


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.164...26.11.165

## [26.11.164] - 2026-11-28

## What's Changed
* feat(usage): redesign the usage popover by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/393
* fix(composer): let the footer's model and agent chips shrink instead of overlapping by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/391
* fix(settings): show the theme generator's picks as radio menus with an Older models submenu by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/390
* fix(editor): measure the draft's height in the field's own font by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/392


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.163...26.11.164

## [26.11.163] - 2026-11-28

## What's Changed
* refactor(workspace): split crates by domain, add patchwork-daemon, and move UI under apps/desktop by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/376
* refactor: remove unused RPC server, client, protocol, and Settings Devices page by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/377
* refactor: vendor GPUI, add the Android client, and use GPUI's hot reload by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/378
* feat(dev): hot reload bar and function keys for dx by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/379
* fix(ui): match the composer's project and machine controls to the folder chip by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/380
* feat(dev): compact colour-coded dx output under cargo run desktop by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/381
* refactor(sidebar): remove the GitHub Issues view; sidebar keys are Ctrl+1 to Ctrl+5 by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/382
* refactor(workspace): layer the crates into model, core, client, design, views and features by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/383
* refactor(gpui): build on gpui-kit from crates.io and drop vendor/ by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/384
* docs(agents): add the context menu rules by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/386
* fix(dev): keep dx hot patching working under cargo run desktop by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/385
* refactor(ui): one shared context menu for every picker, and no hover tooltips by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/387
* feat(composer): group Antigravity's orchestrator and other vendors' models in submenus by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/388
* fix(orchestrator): draw the pinned route chip as a box concentric with the composer by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/389


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.162...26.11.163

## [26.11.162] - 2026-11-25

## What's Changed
* fix(ui): even out spacing and padding across the app by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/375


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.161...26.11.162

## [26.11.161] - 2026-11-25

## What's Changed
* fix(composer): list a CLI's models once it is installed after launch by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/373
* fix(setup): restart after setup installs an agent CLI by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/374


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.160...26.11.161

## [26.11.160] - 2026-11-25

## What's Changed
* feat(gateway): send pictures and screenshots to chat apps, with a separate permission to see the screen by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/370
* feat(keys): Meta+Q quits Patchwork by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/371
* fix(settings): line the permissions scope dropdown up with the separator by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/372


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.159...26.11.160

## [26.11.159] - 2026-11-25

## What's Changed
* fix(antigravity): questions agy asks with ask_question show the question popup by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/369


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.158...26.11.159

## [26.11.158] - 2026-11-25

## What's Changed
* feat(palette): prompt for layout name after selecting Save layout by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/368


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.157...26.11.158

## [26.11.157] - 2026-11-25

## What's Changed
* fix(sidebar): working tasks show a spinner again, so work in other projects is visible by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/367


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.156...26.11.157

## [26.11.156] - 2026-11-25

## What's Changed
* fix(windows): agents no longer fail to start because the command line is too long by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/365
* fix(workspace): the error toast stays until closed and can save the logs by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/366


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.155...26.11.156

## [26.11.155] - 2026-11-24

## What's Changed
* feat(sidebar): drag tasks to reorder them in a project or move them into a folder by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/358
* docs(agents): finished changes are pushed and merged without waiting to be asked by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/360
* fix(settings): no more big gaps under the page header and release versions by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/359
* docs(agents): AGENTS.md is a short set of Git rules by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/361
* fix(antigravity): resumed chats run the current Patchwork's hooks, not a stale program path by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/362
* chore(status-bar): drop the working, done and idle text by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/363
* fix(linux): the title bar and taskbar show Patchwork's icon on KDE Wayland by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/364


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.154...26.11.155

## [26.11.154] - 2026-11-24

## What's Changed
* fix(linux): agents started from the AppImage keep working after it is moved or updated by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/354
* fix(agents): new agents run with full access like tasks, instead of asking at every tool by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/355
* fix(chat): an agent's chat shows alone, without a tab by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/356
* fix(sidebar): working tasks show their time instead of a spinner by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/357


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.153...26.11.154

## [26.11.153] - 2026-11-24

## What's Changed
* feat(settings): choose whether tasks open in the current tab or a new one by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/352
* fix(chat): dragging a tab shows a straight line where it will land by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/353


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.152...26.11.153

## [26.11.152] - 2026-11-24

## What's Changed
* feat(chat): the open task always has a tab, each project keeps its own, and + adds one by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/348
* fix(linux): the window shows Patchwork's icon in the title bar and dock on Wayland by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/349
* feat(chat): split the chat into panes, each with its own tabs, and arrange them with shortcuts, presets and saved layouts by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/350
* feat(settings): grouped settings with a header for each page, and a Shortcuts page to search, inspect and give commands more than one key by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/351


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.151...26.11.152

## [26.11.151] - 2026-11-24

## What's Changed
* chore(issues): remove Linear support from the Issues sidebar by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/343
* feat(sidebar): Ctrl+4 opens Issues, and the shortcuts above it shift up one by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/344
* fix(chat): a single tab shows in the strip instead of only appearing with a second by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/346
* fix(terminal): open and switch shells in the project's folder, not the last one by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/345
* fix(sidebar): the Source Control change count no longer overlaps the Issues icon by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/347


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.150...26.11.151

## [26.11.150] - 2026-11-24

## What's Changed
* ci(release): release notes are GitHub's generated notes, without AI highlights by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/327
* docs(agents): agent rules cover only git and the no-tests rule by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/328
* feat(site): Discord link in the navigation and footer by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/329
* feat(import): Antigravity import now includes conversations started in agy by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/330
* feat(diff): click diff lines to leave comments and send them to chat by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/332
* feat(files): open PDF files as scrolling pages in the workspace by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/333
* docs(vault): update Security settings references to Vault by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/337
* fix(usage): sidebar preview rings show the 5-hour limit instead of the fullest window by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/331
* feat(quilts): pick elements in the preview to send their selector, HTML, and styles to chat by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/334
* feat(scheduled): trigger tasks on GitHub pull requests, failed checks, or local webhooks by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/335
* feat(settings): rename Security settings to Vault by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/336
* feat(providers): CLI update checks and notifications, model version warnings, and Qwen, Kimi, and Auggie agents by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/338
* feat(chat): open multiple chats in tabs via the right-click menu and close with Ctrl+W by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/339
* feat(issues): browse GitHub and Linear issues in the sidebar and start tasks from them by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/340
* fix(sidebar): remove Background and Open folder from the chat right-click menu by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/341
* feat(chat): continue Claude Code and Codex chats in a terminal and bring them back by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/342


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.149...26.11.150

## [26.11.149] - 2026-11-24

## What's Changed
* fix(chat): empty numbered list items no longer draw their numbers on top of each other by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/324
* fix(sidebar): only folders can be dropped on the project list by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/325
* fix(antigravity): one Stop ends a swarm whose workers are still running by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/326


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.148...26.11.149

## [26.11.148] - 2026-11-24

## What's Changed
* fix(opencode): long chats no longer fail to start on OpenCode 1 with "filename or extension is too long" by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/323


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.147...26.11.148

## [26.11.147] - 2026-11-24

## What's Changed
* fix(swarm): Antigravity swarm replies end when their workers stop by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/319
* fix(usage): Antigravity limits group by model family and refresh on demand by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/320
* fix(antigravity): a probe that could not run no longer reads as signed out by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/321
* fix(canvas): the diff keeps its scroll position when the project changes by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/322


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.146...26.11.147

## [26.11.146] - 2026-11-23

## What's Changed
* feat(settings): synced backgrounds, Chat and Logs panes, and shown thoughts by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/318
* fix(antigravity): Gemini no longer gets a system prompt or chat personality by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/317


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.145...26.11.146

## [26.11.145] - 2026-11-23

## What's Changed
* chore: remove the test suite and the daily release build check by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/314
* refactor(providers): flatten the Claude, OpenCode and API provider modules by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/315
* fix(antigravity): swarm workers show up and stay open with released agy builds by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/316


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.144...26.11.145

## [26.11.144] - 2026-11-23

## What's Changed
* chore(deps): update cookie, heapless and rustix past their security advisories by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/310
* feat(granular): chats get an orchestrator that plans and reviews and an executor that does the work, replacing the reviewer and fallback by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/311
* fix(antigravity): sub agent work shows in its own chat, edits show line counts, and titles come from agy by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/312
* fix(build): Windows and Mac builds and the SSH helper compile again by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/313


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.143...26.11.144

## [26.11.143] - 2026-11-23

## What's Changed
* fix(antigravity): model, effort and mode changes apply without restarting agy, and Full Access stops asking by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/309


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.142...26.11.143

## [26.11.142] - 2026-11-23

## What's Changed
* fix(antigravity): steers, compaction and the context ring stay correct across replies by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/308


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.141...26.11.142

## [26.11.141] - 2026-11-23

## What's Changed
* fix(antigravity): the context ring shows agy's real context instead of dropping after each reply by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/306
* fix(antigravity): a message sent to an idle agy shows as working right away, through /compact too by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/307


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.140...26.11.141

## [26.11.140] - 2026-11-23

## What's Changed
* fix(chat): a stopped compaction no longer shows "Context compacted" by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/303
* fix(antigravity): steers, approvals, errors and agy's own work behave correctly by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/304
* feat(antigravity): long replies compact themselves when they fill the context window by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/305


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.139...26.11.140

## [26.11.139] - 2026-11-23

## What's Changed
* docs(agents): unify agent instructions into AGENTS.md by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/299
* ci(release): auto-version manual releases and skip pre-push on tags by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/300
* ci: speed up CI and release builds and add prebuilt Linux CI image by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/301
* fix(chat): reset context ring and warning after compacting by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/302


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.138...26.11.139

## [26.11.138] - 2026-11-22

## What's Changed
* docs: add GEMINI.md matching CLAUDE.md project rules by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/297
* fix(sidebar): exporting a task now opens the save dialog on Linux by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/298


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.137...26.11.138

## [26.11.137] - 2026-11-22

## What's Changed
* fix(deps): update url to 2.5.9 for RUSTSEC-2026-0592 by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/294
* fix(antigravity): keep ACP warm between turns, fix live thinking and usage plan badge by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/295
* ci(release): bump all workspace crates in Cargo.lock on release by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/296


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.136...26.11.137

## [26.11.136] - 2026-11-22

## What's Changed
* feat(antigravity): connect over ACP with Google sign-in, dynamic models, and swarm support by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/293


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.135...26.11.136

## [26.11.135] - 2026-11-22

## What's Changed
* fix(panel): pressing Enter in the composer no longer sends keys to the terminal by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/291
* refactor(app): pages and dialogs get their own crates, and bots are agents everywhere by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/292


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.134...26.11.135

## [26.11.134] - 2026-11-22

## What's Changed
* feat(quilts): Artifacts is now Quilts, a themed page with Patch the mascot by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/287
* perf(build): debug builds of the app rebuild faster after an edit by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/288
* refactor(app): the app is split into ui, settings, sidecar and android crates by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/289
* perf(build): the released app is smaller and built with cross-crate optimization by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/290


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.133...26.11.134

## [26.11.133] - 2026-11-21

**v26.11.133** · 2 changes from 1 contributor

- **Claude artifacts without prompts.** Claude creates and updates artifacts without asking for permission each time, with versions still available to go back to.

<details>
<summary>Full changelog</summary>

## What's Changed
* fix(chat): Claude makes artifacts without asking for permission by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/286


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.132...26.11.133

</details>

## [26.11.132] - 2026-11-21

**v26.11.132** · 4 changes from 1 contributor

- **Android tools for new projects.** Agents now get the android_* tools when a project has no app yet, and in chats that create the app.
- **Worktree chip follows your project setting.** The Worktree or Project folder chip stays visible during tasks and new tasks start on the project's chosen location.

### Plus 1 more bug fix.

<details>
<summary>Full changelog</summary>

## What's Changed
* fix(android): agents get the Android tools before the project holds an app by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/283
* fix(sidebar): a working task's spinner lines up with the times by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/284
* feat(worktrees): the composer's worktree chip always shows and matches the project's setting by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/285


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.131...26.11.132

</details>

## [26.11.131] - 2026-11-21

**v26.11.131** · 12 changes from 1 contributor

- **Per-task worktrees.** Choose whether each task works in its own worktree or directly in the project folder before sending its first message.
- **Branch changes view.** Source Control shows every file a task's branch changed since it left the base branch, committed or not.
- **Live changed files.** A running reply's changed files update as it works, and Source Control catches changes made outside the app.
- **Safe checkpoint restore.** Restoring a checkpoint is refused while another task works in the same folder, so other tasks' newer work is kept.
- **Editor opens task worktree.** Open in editor from a task with a worktree opens that worktree, so the editor shows the task's changes.
- **Kept new files.** Discarding a new file no longer deletes it for good when the Trash can't take it; the file is kept and you're told.
- **Worktree cleanup keeps ignored files.** Cleanup no longer deletes git-ignored files such as an edited .env when it keeps a worktree with uncommitted changes.

### Plus 3 more bug fixes.

<details>
<summary>Full changelog</summary>

## What's Changed
* fix(chat): Open in editor and Open folder open the task's worktree by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/272
* fix(chat): changed files stay in sync with the project by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/274
* feat(worktrees): choose whether a task works in a worktree or the project folder by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/273
* fix(chat): restoring a checkpoint keeps work it shouldn't touch by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/276
* fix(source-control): a new file the Trash can't take is kept, not deleted by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/279
* fix(ui): icons say what their actions do by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/275
* fix(artifacts): an artifact's id can't name a path outside its folder by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/280
* feat(app): error popups slide away after 5 seconds by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/282
* feat(source-control): see everything a task's branch changed since it left the base branch by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/281
* fix(worktrees): discarding a shared worktree names the tasks that lose work too by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/277
* fix(worktrees): cleanup keeps ignored files such as .env by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/278


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.130...26.11.131

</details>

## [26.11.130] - 2026-11-21

**v26.11.130** · 6 changes from 1 contributor

- **Agent artifacts.** Agents can make pages, charts, diagrams, documents and slide decks that you open, pin and step through by version.
- **SVG pictures in chat.** SVG code blocks in agent replies now draw as pictures, with the source shown if the image can't be drawn.
- **Android auto rebuild on save.** Saving a Kotlin or Java file rebuilds and reloads your native Android app on the emulator or device without pressing Run.
- **Desktop-style text selection.** Selecting, copying and pasting text now works as in a desktop editor and terminal, so Ctrl+C copies what you selected.

### Plus 1 more performance improvement.

<details>
<summary>Full changelog</summary>

## What's Changed
* feat(chat): SVG code blocks in replies draw as pictures by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/268
* feat(android): saving a Kotlin or Java file rebuilds the app on the emulator by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/267
* perf(app): moving backdrops, spinners and avatars redraw only themselves, in step by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/269
* fix(selection): selecting, copying and pasting text work as in a desktop editor and terminal by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/270
* feat(artifacts): agents make pages, charts and documents you can open, pin and step through by version by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/271


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.129...26.11.130

</details>

## [26.11.129] - 2026-11-20

**v26.11.129** · 2 changes from 1 contributor

<details>
<summary>Full changelog</summary>

## What's Changed
* refactor(app): a poisoned lock no longer panics, and repeated and dead code is gone across the app by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/266


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.128...26.11.129

</details>

## [26.11.128] - 2026-11-20

**v26.11.128** · 2 changes from 1 contributor

<details>
<summary>Full changelog</summary>

## What's Changed
* refactor(settings): settings screens share one set of dropdowns, switches and form controls by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/265


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.127...26.11.128

</details>

## [26.11.127] - 2026-11-20

**v26.11.127** · 2 changes from 1 contributor

- **Stable provider colours on Costs.** Each provider keeps one fixed colour across Costs charts, legends and rows, so Claude stays orange, Codex white and API blue.

<details>
<summary>Full changelog</summary>

## What's Changed
* feat(settings): Costs shows Claude in orange, Codex in white and API in blue by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/264


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.126...26.11.127

</details>

## [26.11.126] - 2026-11-20

**v26.11.126** · 2 changes from 1 contributor

- **Redesigned Costs dashboard.** Settings Costs page now shows a Cost or Tokens switch, an overview, and per-provider lines to see totals and changes over time.

<details>
<summary>Full changelog</summary>

## What's Changed
* feat(settings): a redesigned Costs dashboard with a cost/tokens switch, overview and provider lines by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/263


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.125...26.11.126

</details>

## [26.11.125] - 2026-11-19

**v26.11.125** · 2 changes from 1 contributor

<details>
<summary>Full changelog</summary>

## What's Changed
* docs(release): a step-by-step release guide with the commands for each step by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/262


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.124...26.11.125

</details>

## [26.11.124] - 2026-11-19

**v26.11.124** · 2 changes from 1 contributor

- **Reliable Mac downloads.** Every release now ships with the Mac download, since publishing waits until all three platform builds finish.

<details>
<summary>Full changelog</summary>

## What's Changed
* ci(release): publish once all three platforms are built, with one release commit by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/261


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.123...26.11.124

</details>

## [26.11.123] - 2026-11-19

**v26.11.123** · 3 changes from 1 contributor

- **Costs page in Settings.** Settings now has a Costs page showing estimated spend and token use over time, broken down by provider, model, project, and chat.
- **No more prompts for rm, sudo, and dd.** Commands containing rm, sudo, or dd now run without a Run command prompt in Auto and Full access modes.

<details>
<summary>Full changelog</summary>

## What's Changed
* fix(settings): rm, sudo and dd no longer ask by default by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/259
* feat(settings): a Costs page breaks down tokens and estimated spend by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/260


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.122...26.11.123

</details>

## [26.11.122] - 2026-11-19

**v26.11.122** · 3 changes from 1 contributor

- **Attached files read without prompts.** Files and folders you attach to a message are now read directly, with no permission prompt, in every access mode.
- **Skills load in Auto and Full access.** Skills such as claude-api now load without a Use Skill prompt in Auto and Full access, so turns no longer stop.

<details>
<summary>Full changelog</summary>

## What's Changed
* fix(chat): files and folders you attach are read without asking by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/257
* fix(chat): skills load without asking in Auto and Full access by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/258


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.121...26.11.122

</details>

## [26.11.121] - 2026-11-19

**v26.11.121** · 3 changes from 1 contributor

**2 bug fixes.**

<details>
<summary>Full changelog</summary>

## What's Changed
* fix(sidebar): the archive button now sits over a task's spinner by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/255
* fix(bots): an agent's details panel starts closed by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/256


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.120...26.11.121

</details>

## [26.11.120] - 2026-11-19

**v26.11.120** · 4 changes from 1 contributor

- **Task spinners in the sidebar.** Task rows in the sidebar show a spinner while a reply runs, so you can see which tasks are working.

### Plus 1 more bug fix.

<details>
<summary>Full changelog</summary>

## What's Changed
* ci(release): release commits no longer rebuild the apps, and runs are named for what they do by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/253
* feat(sidebar): task rows show a spinner while a reply runs by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/252
* fix(chat): the composer's worktree status updates as soon as Source Control does by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/254


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.119...26.11.120

</details>

## [26.11.119] - 2026-11-19

**v26.11.119** · 2 changes from 1 contributor

- **Conflict resolution in app.** Resolve merge conflicts directly in the app instead of switching to another editor to fix conflicted files.
- **Blame and file history.** See who last changed each line and which commits changed a file, right inside the app.
- **Credential prompts for Git.** Git operations that need a password or passphrase now prompt you in the app instead of failing silently.

<details>
<summary>Full changelog</summary>

## What's Changed
* feat(source-control): resolve conflicts, blame and file history in the app, and task worktrees in the project folder by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/251


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.118...26.11.119

</details>

## [26.11.118] - 2026-11-19

**v26.11.118** · 2 changes from 1 contributor

- **Sidebar task times.** Task rows in the sidebar always show the time, even while a task is running, and no longer leave an empty gap in projects without git.

<details>
<summary>Full changelog</summary>

## What's Changed
* feat(sidebar): task rows show the time instead of a spinner by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/250


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.117...26.11.118

</details>

## [26.11.117] - 2026-11-19

**v26.11.117** · 4 changes from 1 contributor

- **Agents section.** The sidebar section formerly called Bots is now titled Agents, including its archive group.
- **Random bot names.** New bots get a random two-word name like Quiet Heron instead of Bot, Bot 2, Bot 3.

### Plus 1 more bug fix.

<details>
<summary>Full changelog</summary>

## What's Changed
* fix(sidebar): archived bots highlight on hover by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/247
* feat(sidebar): the bots section is now called Agents by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/248
* feat(bots): new bots get a random name by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/249


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.116...26.11.117

</details>

## [26.11.116] - 2026-11-19

**v26.11.116** · 5 changes from 1 contributor

- **Worktree recovery.** Tasks whose worktree was removed are recreated, and they no longer fall back to working in the project's own folder.
- **Drag selection across chats.** Text selection now keeps extending through long chats when messages have scrolled out of view.

### Plus 2 more bug fixes.

<details>
<summary>Full changelog</summary>

## What's Changed
* fix(worktrees): missing worktrees are made again, and a task never works in its project's folder instead by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/243
* fix(chat): the search and editor controls float over the transcript by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/244
* fix(chat): a drag selection carries on through messages scrolled out of view by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/245
* fix(workspace): the status bar no longer has a changes button by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/246


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.115...26.11.116

</details>

## [26.11.115] - 2026-11-18

**v26.11.115** · 4 changes from 1 contributor

- **Archived bot deletion.** Right-click an archived bot to restore or delete it directly, with confirmation before deleting, without restoring it first.

### Plus 1 more bug fix.

<details>
<summary>Full changelog</summary>

## What's Changed
* fix(sidebar): task rows show their worktree mark from the start, and hide the time under the archive button by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/241
* feat(settings): clean up worktrees with buttons, and one set of worktree settings for every project by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/242
* feat(sidebar): delete or restore an archived bot by right-clicking it by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/240


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.114...26.11.115

</details>

## [26.11.114] - 2026-11-18

**v26.11.114** · 3 changes from 1 contributor

- **Forks share their task's worktree.** A forked task now works in its source task's worktree by default, and worktrees clean themselves up when no longer needed.

### Plus 1 more bug fix.

<details>
<summary>Full changelog</summary>

## What's Changed
* fix(permissions): commands that use shell variables no longer ask when they are allowed by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/238
* feat(worktrees): forks share their task's worktree, and worktrees clean themselves up by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/239


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.113...26.11.114

</details>

## [26.11.113] - 2026-11-18

**v26.11.113** · 6 changes from 1 contributor

- **Terminal opens in your task's worktree.** Ctrl+` now opens a shell already in the open task's worktree instead of the project folder or the last shell used.
- **Git push, reset and clean run without prompts.** With Commands set to Allow, git push, git reset and git clean no longer ask for approval.

### Plus 2 more bug fixes.

<details>
<summary>Full changelog</summary>

## What's Changed
* fix(chat): dragging in a dialog no longer highlights the chat behind it by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/233
* feat(bots): bigger bot avatars in the bot list and chat by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/234
* fix(sidebar): task row times and spinners line up with or without the branch mark by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/235
* feat(terminal): the terminal key opens in the open task's worktree by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/236
* fix(permissions): git push, reset and clean no longer ask when commands are allowed by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/237


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.112...26.11.113

</details>

## [26.11.112] - 2026-11-18

**v26.11.112** · 3 changes from 1 contributor

- **Source Control pull.** Source Control now has a Pull button and shows when a branch is behind its remote.

<details>
<summary>Full changelog</summary>

## What's Changed
* docs(git): a push from a task worktree commits on the task branch first by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/231
* fix(source-control): task worktrees pull, prune and clean up after themselves by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/232


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.111...26.11.112

</details>

## [26.11.111] - 2026-11-18

## What's Changed
* feat(source-control): the panel shows the open task's worktree by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/229
* feat(status-bar): the task title no longer shows in the status bar by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/230


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.110...26.11.111

## [26.11.110] - 2026-11-18

## What's Changed
* feat(release): update notes lead with highlights and fold GitHub's full list by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/227
* ci(release): the notes step no longer stops on a quote in a comment by @PolarisPyra in https://github.com/PolarisPyra/Patchwork/pull/228


**Full Changelog**: https://github.com/PolarisPyra/Patchwork/compare/26.11.109...26.11.110

## [26.11.109] - 2026-11-18

**26.11.109** · 2 changes from 1 contributor

- **Accurate merge status.** Patchwork now fetches the remote in the background and ignores commits already on the default branch after squash merges

<details>
<summary>Full changelog</summary>

### Changed

- A task's worktree status (files changed, commits and its menu) now sits at the right end of the composer's controls, just before Format. Attached images take its old place on the line just above the message box. by [PolarisPyra in #226](https://github.com/PolarisPyra/Patchwork/pull/226)

### Fixed

- A task's worktree kept showing a commit to merge after its pull request was squash-merged. Patchwork now fetches the project's remote in the background and no longer counts commits whose changes are already on the remote's default branch. by [PolarisPyra in #225](https://github.com/PolarisPyra/Patchwork/pull/225)

</details>

## [26.11.108] - 2026-11-18

**26.11.108** · 1 change from 1 contributor

- **Stop now ends agent commands.** Stop now ends all commands the agent started, including background ones, in API provider chats.

<details>
<summary>Full changelog</summary>

### Fixed

- In chats with an API provider, pressing Stop left the commands the agent had started running, including ones in the background, and the Stop button stayed up while pressing it again did nothing. Stop now ends those commands as well. by [PolarisPyra in #224](https://github.com/PolarisPyra/Patchwork/pull/224)

</details>

## [26.11.107] - 2026-11-18

**26.11.107** · 2 changes from 1 contributor

- **Worktree status and background commands.** See commits behind and update, switch back, or retry from a task worktree, and reopen background commands
- **Unified controls and goals.** Set goals during any reply, clear them mid-turn, use the same controls with any agent, and Antigravity lists slash commands

<details>
<summary>Full changelog</summary>

### Changed

- A task's worktree now shows how many commits it is behind the project, with Update to catch up, Switch back when it is on another branch, and Retry when a git step times out; its menu copies the path or opens a terminal or file manager. Background commands that stopped when Patchwork closed stay in the chat with Run again and Dismiss, and the sidebar marks tasks that run in a worktree. by [PolarisPyra in #220](https://github.com/PolarisPyra/Patchwork/pull/220)
- A chat now offers the same controls whichever agent runs it, so plan mode, the stop buttons on single subagents and background commands, the prompt to resume after a long pause, and the sub-agent slots in granular settings are gone, and the hooks in Settings → Extensions list only the five events every agent sends. Patchwork runs goals itself for every agent: you can set one while a reply is running, Clear goal shows during a turn, the messages that keep a goal going stay out of the chat, and a goal pauses after two replies that take no action. Antigravity chats list Patchwork's own slash commands in the chat box. by [PolarisPyra in #223](https://github.com/PolarisPyra/Patchwork/pull/223)

</details>

## [26.11.106] - 2026-11-18

**26.11.106** · 2 changes from 1 contributor

- **Worktree status.** View changed files and merge or discard them from the new worktree status above the chat box.

<details>
<summary>Full changelog</summary>

### Changed

- A task's worktree status now sits on the line above the chat box, to the left of the context and token counts. It stays empty until the task has something to merge, and clicking it lists the changed files with Discard and Merge below them. Attaching an image, file or folder no longer pushes the token counts away from the chat box. by [PolarisPyra in #217](https://github.com/PolarisPyra/Patchwork/pull/217)

### Fixed

- Pressing Stop while the agent was running a command took up to five seconds to end the reply, with no sign that the click had worked. A reply now ends within two seconds, and pressing Stop again ends it right away. by [PolarisPyra in #218](https://github.com/PolarisPyra/Patchwork/pull/218)

</details>

## [26.11.105] - 2026-11-18

**26.11.105** · 5 changes from 1 contributor

- **Bot details in chat.** See a bot's details beside its chat, toggle them with the gear button, and open its files in the editor.
- **Restore last view on open.** Patchwork reopens the same chat, bot page, or Orchestrator page you had open.

<details>
<summary>Full changelog</summary>

### Added

- A bot's chat shows the bot's details beside it, as the bot's page does, open by default and over the chat's own background. A gear button in the chat's header shows or hides them, and "Open in editor" opens the bot's files. Bot details in a bot's sidebar menu opens its chat with the details beside it. by [PolarisPyra in #212](https://github.com/PolarisPyra/Patchwork/pull/212)

### Changed

- Hovering a bot in the sidebar shows an archive button where its chat app mark sits, and the bot's agent logo lines up with the logos on the chat rows below it. by [PolarisPyra in #213](https://github.com/PolarisPyra/Patchwork/pull/213)
- A bot that answers in a chat app keeps one ongoing chat, so its details no longer show "New conversation" or a list of conversations, and its Activity tab no longer counts conversations. Other bots keep all three. The icons in the details rows line up with the first letter of their headings. by [PolarisPyra in #214](https://github.com/PolarisPyra/Patchwork/pull/214)
- In the chat of a bot that answers in a chat app, each Patchwork tool the bot runs, such as reading a chat or starting one, shows as a small centred pill with an icon and a few words in place of a full tool step, so the bot's history is quicker to scan. by [PolarisPyra in #215](https://github.com/PolarisPyra/Patchwork/pull/215)
- Patchwork opens on whatever it showed when it was closed: the same chat, the same bot's page, or the Orchestrator page. Before, it always opened on the Orchestrator page with the last chat behind it. by [PolarisPyra in #216](https://github.com/PolarisPyra/Patchwork/pull/216)

</details>

## [26.11.104] - 2026-11-18

**26.11.104** · 2 changes from 1 contributor

- **Ongoing bot chats.** Each bot keeps one ongoing chat, and each chat app gets its own bot with a status icon.

<details>
<summary>Full changelog</summary>

### Changed

- Each bot now keeps one ongoing chat, which opens when you click the bot in the sidebar. Its page is under Details in the bot's right-click menu, and its routines still start runs of their own under it. Each chat app, such as Discord, now gets its own bot the first time it sends a message, all of its conversations go into that bot's chat, and a phone icon on the bot's row is green while you message from the app, yellow while it is connected and red when it is offline. by [PolarisPyra in #211](https://github.com/PolarisPyra/Patchwork/pull/211)

### Removed

- A bot's picture on its page no longer has a shadow under it. by [PolarisPyra in #210](https://github.com/PolarisPyra/Patchwork/pull/210)

</details>

## [26.11.103] - 2026-11-18

**26.11.103** · 5 changes from 1 contributor

- **Isolated tasks.** Run tasks in their own project copies and branches, so parallel tasks never edit the same files.
- **Bots sidebar.** Manage bots with their own pages, schedules, and allowed computer actions from the sidebar.
- **Persistent command sessions.** Commands continue in the previous folder and keep its exported variables instead of restarting in the project folder.
- **Background chat app conversations.** Chat app conversations now stay in the chat app and don't clutter the sidebar or notifications.
- **Vault timeout.** Set the vault to open without its password after a chosen timeout, or never.

<details>
<summary>Full changelog</summary>

### Added

- Settings → Security has a Vault timeout dropdown for a vault with a password: 1 hour, 4 hours, On system lock, On restart or Never. With Never, the system keychain keeps the vault's key, so the vault opens without its password when Patchwork starts. by [PolarisPyra in #203](https://github.com/PolarisPyra/Patchwork/pull/203)
- A new task in a git project now works in its own copy of the project on its own branch, so tasks running side by side never edit the same files. A strip above the chat box lists the task's changed files with Merge and Discard, and a project's right-click menu has Edit tasks in the project folder to turn this off. by [PolarisPyra in #208](https://github.com/PolarisPyra/Patchwork/pull/208)
- The sidebar has a Bots section in place of Chats. Each bot has an avatar, its own page and chat box, and a Details panel with its conversations, files and computer, and it can run on a schedule from Settings → Scheduled. On a bot's Computer tab you can turn off running commands, editing files, fetching web pages and each MCP server, and its runs can't use them. Chats outside a project are found through search and the Archived page. by [PolarisPyra in #209](https://github.com/PolarisPyra/Patchwork/pull/209)

### Changed

- A conversation started from a connected chat app now runs in the background. It no longer appears as a new chat in the sidebar or sends desktop notifications, and its replies go only to the chat app. by [PolarisPyra in #204](https://github.com/PolarisPyra/Patchwork/pull/204)
- When an agent runs commands through Patchwork, each command now starts in the folder where the previous one ended, as long as that folder is inside the project, and keeps the variables the previous one exported. Before, every command started fresh in the project folder. by [PolarisPyra in #205](https://github.com/PolarisPyra/Patchwork/pull/205)

</details>

## [26.11.102] - 2026-11-17

**26.11.102** · 1 change from 1 contributor

- **Readable chat timeline.** The chat timeline stays still under your pointer with an even ladder and highlights the current turn.

<details>
<summary>Full changelog</summary>

### Fixed

- In a long chat, the turn timeline beside the chat drew uneven strips and spread them around the pointer, which made it hard to read and slow to follow the mouse. It is now an even ladder that stays still under the pointer, and the turn you are reading has the widest lit strip. by [PolarisPyra in #202](https://github.com/PolarisPyra/Patchwork/pull/202)

</details>

## [26.11.101] - 2026-11-17

Behind-the-scenes improvements, with nothing new to see.

## [26.11.100] - 2026-11-17

**26.11.100** · 5 changes from 1 contributor

- **Select turns in long chats.** Long chats now spread out turns near your pointer so you can pick individual turns.
- **Copy saved secrets.** You can now copy a saved secret directly from Security settings while viewing it.
- **Chat apps wait for vault unlock.** Chat apps now wait for you to unlock the vault instead of connecting or showing errors.
- **Recovery key download fixed.** The recovery key download now saves the key file and tells you where it went.

<details>
<summary>Full changelog</summary>

### Added

- A saved secret in Settings → Security has a Copy button while its value is shown. by [PolarisPyra in #198](https://github.com/PolarisPyra/Patchwork/pull/198)

### Changed

- In a chat with many turns, the turn timeline beside the chat spreads apart the turns near the pointer, so each one can be picked. The first turn of each day and the first after a compact are drawn longer, and turns that edited files slightly longer. A long chat used to draw its turns as one solid bar. by [PolarisPyra in #196](https://github.com/PolarisPyra/Patchwork/pull/196)

### Fixed

- In Settings → Security, showing a saved secret moved its field to a new line under the name. The field now stays where it is and grows downward to fit the value. by [PolarisPyra in #197](https://github.com/PolarisPyra/Patchwork/pull/197)
- The Download button for a new recovery key in Settings → Security saved nothing. It now saves the key as a text file in your Downloads folder and says where it went. by [PolarisPyra in #200](https://github.com/PolarisPyra/Patchwork/pull/200)

### Security

- No chat app connects while the vault is locked. Settings → Gateway shows each one as waiting for the vault, and they connect once it is unlocked. Before, a chat app with a saved token showed an error asking for the token, and one that needs no token connected anyway. by [PolarisPyra in #199](https://github.com/PolarisPyra/Patchwork/pull/199)

</details>

## [26.11.99] - 2026-11-17

**26.11.99** · 2 changes from 1 contributor

- **Chat replies and naming.** You can see chat replies as they are written and refer to chats by loose name or 'it'

<details>
<summary>Full changelog</summary>

### Changed

- In Settings → Security, each saved secret now sits in a field of dots with the show button inside it, like the password fields above it. Showing one asks for your password in that same field, where it used to add a row with its own Show button. by [PolarisPyra in #194](https://github.com/PolarisPyra/Patchwork/pull/194)
- A chat app now gets the reply as it is written instead of a note for every step, and replies run to about 250 characters unless more is needed. Notices about other chats are shorter too. The chat app's logo in the task list moves to the chat its conversation is working with and dims after ten minutes without use. Messages typed on the computer are no longer copied to the chat app. You can name a chat loosely or with a typo, or say "it" for the one you last talked about. The Continue here button and the open command are gone. by [PolarisPyra in #195](https://github.com/PolarisPyra/Patchwork/pull/195)

</details>

## [26.11.97] - 2026-11-17

**26.11.97** · 3 changes from 1 contributor

- **Download recovery key.** Save your recovery key to a text file that only your user account can read.
- **Show passwords individually.** Show or hide each password field separately instead of all at once.

<details>
<summary>Full changelog</summary>

### Added

- Settings → Security now has a Download button next to a new recovery key. It saves the key to a text file that only your user account can read. by [PolarisPyra in #190](https://github.com/PolarisPyra/Patchwork/pull/190)

### Changed

- In Settings → Security, each password field now has its own eye button that shows or hides only that field. It replaces the single button beside Remove password, which showed every field at once. by [PolarisPyra in #191](https://github.com/PolarisPyra/Patchwork/pull/191)

### Removed

- Settings → Gateway no longer has an eye button beside each chat app's token field. A token stays hidden while you type it, and once saved you can view it in Settings → Security. by [PolarisPyra in #192](https://github.com/PolarisPyra/Patchwork/pull/192)

</details>

## [26.11.96] - 2026-11-17

**26.11.96** · 2 changes from 1 contributor

- **Encrypted secret vault.** Set a password to encrypt saved secrets, migrate old keys, and lock when idle
- **Agent environment isolation.** Agents only see the provider keys they sign in with, not other environment variables

<details>
<summary>Full changelog</summary>

### Security

- Patchwork no longer keeps a secret, or the key that opens them, in a plain file. On a system without a keychain it asks you to set a password in Settings, under Security, before it saves anything. Keys an older version left in a file are moved into the vault and the file is deleted. On Linux the vault also locks when the screen locks or the computer goes to sleep, with a switch for it under "Lock when idle". The app turns off its own crash dumps and keeps the vault's key out of the swap file. by [PolarisPyra in #188](https://github.com/PolarisPyra/Patchwork/pull/188)
- An agent no longer sees the API keys of other providers that you keep in environment variables. Each agent keeps only the variables it signs in with itself, and the commands it runs do not see the others either. OpenCode keeps them all, because it reads its own providers' keys from them. by [PolarisPyra in #189](https://github.com/PolarisPyra/Patchwork/pull/189)

</details>

## [26.11.95] - 2026-11-17

**26.11.95** · 3 changes from 1 contributor

- **Natural language Patchwork control.** Ask the agent to manage chats, settings, theme, or open projects; file work starts a supervised chat.
- **Encrypted secret vault and redaction.** Saved secrets are encrypted, lockable, and auditable; logs and replies redact them.

<details>
<summary>Full changelog</summary>

### Changed

- The agent a chat app talks to now controls Patchwork and has no access to your computer's files or commands. Ask it in your own words what is running, or to start, stop or answer a chat, change a setting or the theme, or open a project in the window; for work on files it starts a chat in the project. Under Supervised it asks before it changes anything, it always asks before something that cannot be undone, and of the slash commands only /new and /stop remain. by [PolarisPyra in #186](https://github.com/PolarisPyra/Patchwork/pull/186)

### Security

- API keys, chat app tokens, MCP server values and terminal variables are now encrypted in Patchwork's database, with the key that opens them in the system keychain, or in a file only you can read where there is no keychain. In the new Settings → Security you can set a password that Patchwork asks for after each start, lock the saved secrets, show a saved one with its eye button, and remove the copies earlier versions left behind. A chat app's page and a provider's form no longer show a token or key once it is saved. by [PolarisPyra in #185](https://github.com/PolarisPyra/Patchwork/pull/185)
- Settings → Security now gives a vault with a password a recovery key, can lock the secrets by itself when Patchwork is left alone, asks for the password before showing a saved secret, and lists what chat apps had Patchwork do. Saved secrets are also replaced with [REDACTED] in the logs and in the replies Patchwork saves. The chat app settings are now under Settings → Gateway, and the people who may message the bot are listed there as Pairings. by [PolarisPyra in #187](https://github.com/PolarisPyra/Patchwork/pull/187)

</details>

## [26.11.94] - 2026-11-17

**26.11.94** · 3 changes from 1 contributor

- **Ask about another chat's progress.** Ask a chat app about another chat in your own words and get a short progress report.
- **Chat personalities.** Choose a personality for chat app replies, including Butler, Hype, Pirate, and Terse.

<details>
<summary>Full changelog</summary>

### Added

- From a chat app, you can ask how another chat is going in your own words, such as "what's going on in the reverse engineering task", without naming its project. The agent finds the chat and replies with a short progress report: what it is working on, what is done, what is left, and anything waiting on you. by [PolarisPyra in #181](https://github.com/PolarisPyra/Patchwork/pull/181)
- Chats started from a chat app now reply in a casual teammate's voice. Settings → Gateway service → Personality picks another one. Each personality is a Markdown file in the personalities folder of Patchwork's config folder, and Butler, Hype, Pirate and Terse come with it. The pane shows the folder's path and an example file. by [PolarisPyra in #184](https://github.com/PolarisPyra/Patchwork/pull/184)

### Fixed

- On a chat app's page in Settings → Gateway service, the "Paired with" line sat against the divider under the pairing code. It now has the same spacing as the rows above it. by [PolarisPyra in #182](https://github.com/PolarisPyra/Patchwork/pull/182)

</details>

## [26.11.93] - 2026-11-17

**26.11.93** · 3 changes from 1 contributor

- **Unblocked chat messages.** Search field, Open in editor, and subagents card no longer block clicks on messages and turn rail.
- **Custom notifications.** Settings → Notifications now lets you choose which events notify on desktop and gateway service.
- **Desktop notification opens chat.** Clicking a desktop notification opens its chat.
- **Gateway chat management.** From the gateway service, continue a chat after usage resets or change its agent, model, access, or plan mode.
- **Gateway status and files.** Gateway service shows running chats and delivers long replies and diffs as files.

<details>
<summary>Full changelog</summary>

### Added

- Settings → Notifications chooses which events notify on the desktop and on the gateway service: questions, finished or failed replies, met goals and used-up usage. Clicking a desktop notification opens its chat, and from the gateway service you can continue a chat once its usage resets, change its agent, model, access or plan mode, see which chats are running, and get long replies and diffs as files. by [PolarisPyra in #179](https://github.com/PolarisPyra/Patchwork/pull/179)

### Fixed

- Closing the Usage popover by clicking elsewhere left the Usage button's label and icon bright until you moved the mouse. They now dim as soon as the popover closes. by [PolarisPyra in #176](https://github.com/PolarisPyra/Patchwork/pull/176)
- The search field, "Open in editor" and the subagents card sat over the top right of a chat, so the messages and turn rail under them couldn't be clicked. They now sit in a row above the chat's messages. by [PolarisPyra in #178](https://github.com/PolarisPyra/Patchwork/pull/178)

</details>

## [26.11.92] - 2026-11-17

**26.11.92** · 1 change from 1 contributor

- **Stable chat and accessible turn markers.** Messages stay in place while resizing; screen readers read markers as a slider and announce compacted context.

<details>
<summary>Full changelog</summary>

### Fixed

- Your messages in a chat jumped left and right while the window or the sidebar was resized, and the turn markers on the right edge of the chat could disappear afterwards. Messages now stay in place and the markers stay on screen. The markers' previews also keep underscores and number signs in the words you typed, and screen readers read the markers as a slider and announce when a chat's context is compacted. by [PolarisPyra in #175](https://github.com/PolarisPyra/Patchwork/pull/175)

</details>

## [26.11.91] - 2026-11-17

**26.11.91** · 3 changes from 1 contributor

- **Chat app gateways.** Connect Patchwork to Telegram, Discord, Slack, and other apps, then start or continue chats from them.
- **SSH error reporting.** SSH chats now report errors instead of hanging when the helper stops or the port is taken.
- **API key protection.** Patchwork now reports a problem and preserves other stored keys when saving an API key fails.

<details>
<summary>Full changelog</summary>

### Added

- Settings → Gateways connects Patchwork to Telegram, Discord, Slack, Matrix, Mattermost, Signal, IRC, email, text messages and QQ, with setup steps for each. After you pair, messaging the bot starts a chat on your computer, and the chat app shows its replies, progress and approval requests, along with what you type on the computer. Right-click a chat and pick Continue on to carry it on from a chat app, and a logo beside it in the sidebar shows the app it came from or continues on. by [PolarisPyra in #169](https://github.com/PolarisPyra/Patchwork/pull/169)

### Fixed

- Dragging the window's corner to resize Patchwork made a long chat stutter, at times down to about 20 frames a second. The chat now stays smooth while the window resizes. by [PolarisPyra in #172](https://github.com/PolarisPyra/Patchwork/pull/172)
- A chat on an SSH machine waited forever when Patchwork's helper on that machine stopped answering, and its permission requests never arrived when the port they use was already taken there. The chat now reports an error in both cases. Saving an API key while the stored keys could not be read replaced every other key; Patchwork now reports the problem and leaves the stored keys alone. by [PolarisPyra in #173](https://github.com/PolarisPyra/Patchwork/pull/173)

</details>

## [26.11.90] - 2026-11-16

**26.11.90** · 2 changes from 1 contributor

- **Clear antivirus and firewall blocks.** Patchwork now retries when an antivirus holds files and asks you to allow blocked connections, so MCP servers stay on.
- **OpenCode 1.x works alongside OpenCode 2.** OpenCode 1.x now gets its own database when OpenCode 2 exists, so chats work and imports still find them.

<details>
<summary>Full changelog</summary>

### Fixed

- On Windows, an antivirus such as Bitdefender could stop Patchwork from saving its own files, which turned off MCP servers for the agents, and a blocked connection only said "os error 10013". Patchwork now tries again while an antivirus holds one of its files, and when Windows Firewall or an antivirus blocks a connection it says so and asks you to allow Patchwork through it. The Windows app also shows its name and version in its file details now. by [PolarisPyra in #167](https://github.com/PolarisPyra/Patchwork/pull/167)
- Chats with OpenCode 1.x stopped with "Database is not empty and has no session table" once OpenCode 2 or its desktop app had used the same database, and the update Patchwork suggested installed OpenCode 1.x again. Patchwork now gives OpenCode 1.x a database of its own in that case, so it keeps working without an update, and chats saved there still show up when you import from OpenCode. by [PolarisPyra in #168](https://github.com/PolarisPyra/Patchwork/pull/168)

</details>

## [26.11.89] - 2026-11-16

**26.11.89** · 2 changes from 1 contributor

- **Copy as raw text.** Copy selected chat text as raw text, removing Markdown formatting with plain spacing and tabs.
- **Clear OpenCode update message.** When OpenCode is outdated, see a clear message with the update command instead of a cryptic database error.

<details>
<summary>Full changelog</summary>

### Added

- Right-clicking selected text in a chat now offers Copy as raw text, under Copy. It copies the text as shown, without Markdown: a blank line between paragraphs, each list item on its own line with its bullet or number, and a tab between table cells. by [PolarisPyra in #162](https://github.com/PolarisPyra/Patchwork/pull/162)

### Fixed

- OpenCode chats failed with only "Database is not empty and has no session table" when the OpenCode that Patchwork found was version 1.x and the OpenCode database had been made by version 2.x. The error now says that OpenCode is out of date and gives the command to update it. by [PolarisPyra in #166](https://github.com/PolarisPyra/Patchwork/pull/166)

</details>

## [26.11.88] - 2026-11-16

Behind-the-scenes improvements, with nothing new to see.

## [26.11.87] - 2026-11-16

**26.11.87** · 2 changes from 1 contributor

- **Copy with formatting.** Copying text from chat now preserves paragraphs, lists, headings, code blocks, tables, and inline formatting when pasted.

<details>
<summary>Full changelog</summary>

### Changed

- The buttons that show when you hover a project in the sidebar (sort, new folder, new task) are larger and spaced apart, so they are easier to click. They sit at the right end of the row, on the same highlight as the row instead of a brighter patch, and a long project name now ends before them. by [PolarisPyra in #152](https://github.com/PolarisPyra/Patchwork/pull/152)

### Fixed

- Copying text that ran across several paragraphs, lists, tables or code blocks in a chat lost its formatting and put each block on a plain line, so a paste into a message ran together into one paragraph or one long bullet. The copy now keeps the formatting, so paragraphs, lists, headings, quotes, code blocks, tables, bold, italic, inline code and links paste as they appear in the chat. A selected table is also highlighted across its full width, without dark bars between the columns. by [PolarisPyra in #150](https://github.com/PolarisPyra/Patchwork/pull/150)

</details>

## [26.11.86] - 2026-11-15

**26.11.86** · 1 change from 1 contributor

- **Renamed appearance settings.** Syntax theme, Orchestrator theme, and Chat theme replace Code theme, Orchestrator background, and Chat background.

<details>
<summary>Full changelog</summary>

### Changed

- In Settings → Appearance, Code theme is now called Syntax theme, Orchestrator background is Orchestrator theme, and Chat background is Chat theme. by [PolarisPyra in #149](https://github.com/PolarisPyra/Patchwork/pull/149)

</details>

## [26.11.85] - 2026-11-15

**26.11.85** · 1 change from 1 contributor

- **Independent window and code themes.** Set the window theme, code theme, orchestrator background, and chat background separately in Settings.

<details>
<summary>Full changelog</summary>

### Changed

- Settings → Appearance splits Themes into Window theme and Code theme, and Backgrounds into Orchestrator background and Chat background, each in its own pane. Window theme holds the color schemes and the accent color. The Settings list is wider so the longer names fit. by [PolarisPyra in #148](https://github.com/PolarisPyra/Patchwork/pull/148)

</details>

## [26.11.84] - 2026-11-15

**26.11.84** · 2 changes from 1 contributor

- **Keyboard shortcut for Orchestrator.** Ctrl+1 now opens the Orchestrator page, with Tasks, Changes and Archived moved to Ctrl+2, Ctrl+3 and Ctrl+4.
- **Readable chat with mixed themes.** Chat text and surfaces now use readable colors when a light theme combines with a dark chat background.

<details>
<summary>Full changelog</summary>

### Changed

- Ctrl+1 now opens the Orchestrator page. Tasks, Changes and Archived moved to Ctrl+2, Ctrl+3 and Ctrl+4. Settings → Shortcuts lists the new shortcut as "Show orchestrator". by [PolarisPyra in #146](https://github.com/PolarisPyra/Patchwork/pull/146)

### Fixed

- With a light theme such as Blossom and a dark chat background such as Night sky, the chat's text, the composer and the bars under it were dark on dark and hard to read. The chat now draws its text and surfaces in the colors the Orchestrator page uses for that background: light text over a dark background, dark text over a light one. Text fields such as the composer also kept the previous theme's text color after a theme switch; they now change with the theme. by [PolarisPyra in #147](https://github.com/PolarisPyra/Patchwork/pull/147)

</details>

## [26.11.83] - 2026-11-15

**26.11.83** · 2 changes from 1 contributor

- **Attach files from Orchestrator.** You can now attach files or folders to a request on the Orchestrator page

<details>
<summary>Full changelog</summary>

### Added

- The request box on the Orchestrator page has a plus button, like the chat box, for attaching files or a folder to the next request. Its text now starts the same distance from the edge as in the chat box. by [PolarisPyra in #145](https://github.com/PolarisPyra/Patchwork/pull/145)

### Changed

- The text you type in the chat box now starts closer to the plus button. by [PolarisPyra in #144](https://github.com/PolarisPyra/Patchwork/pull/144)

</details>

## [26.11.82] - 2026-11-15

**26.11.82** · 1 change from 1 contributor

- **Goal banner overflow.** The goal banner above the composer now scrolls after five lines and avoids oversized tooltips.

<details>
<summary>Full changelog</summary>

### Fixed

- A long goal filled the whole chat, and hovering it opened a tooltip taller than the window. The objective in the goal banner above the composer now stops at about five lines and scrolls, and the banner's tooltip shows only its first line. by [PolarisPyra in #143](https://github.com/PolarisPyra/Patchwork/pull/143)

</details>

## [26.11.81] - 2026-11-15

**26.11.81** · 6 changes from 1 contributor

- **Attachment thumbnails for more formats.** Attachment chips now show thumbnails for SVG, BMP, TIFF, ICO, and other pictures the app can draw.

<details>
<summary>Full changelog</summary>

### Changed

- A one-line draft in the chat composer is now the same text size as a longer draft and the rest of the chat. It was larger before. by [PolarisPyra in #137](https://github.com/PolarisPyra/Patchwork/pull/137)
- Every app icon in Settings → General is now a frosted glass tile with the Patchwork cube in that icon's colours. The icon on the app's own file uses the same style. by [PolarisPyra in #138](https://github.com/PolarisPyra/Patchwork/pull/138)
- Files and pictures attached to a message now sit in their own pill above the composer, in a chat and on the Orchestrator page. They used to be inside the chat composer and under the Orchestrator's. The chips in that pill no longer have a box around each one. by [PolarisPyra in #140](https://github.com/PolarisPyra/Patchwork/pull/140)
- Attachment chips now show a thumbnail for SVG, BMP, TIFF, ICO and other pictures the app can draw. Before, only PNG, JPEG, GIF and WEBP had one. by [PolarisPyra in #142](https://github.com/PolarisPyra/Patchwork/pull/142)

### Fixed

- On Linux, the title bar, taskbar and app menu kept showing the icon from when Patchwork was first added to the menu, even after an update or after picking another icon in Settings → General. Patchwork now replaces that icon with the picked one each time it starts, and again when you pick another. by [PolarisPyra in #139](https://github.com/PolarisPyra/Patchwork/pull/139)
- While a chat was working and the composer was empty, the Stop button sat a little to the left of where Send is. It now takes Send's place exactly. by [PolarisPyra in #141](https://github.com/PolarisPyra/Patchwork/pull/141)

</details>

## [26.11.80] - 2026-11-15

**26.11.80** · 2 changes from 1 contributor

- **Paste as file.** Pasting more than 5,000 characters now attaches the text as a file instead of filling the message field

<details>
<summary>Full changelog</summary>

### Added

- Pasting more than 5,000 characters into the composer attaches the text as a file instead of filling the message field. Remove the attachment to drop it. by [PolarisPyra in #136](https://github.com/PolarisPyra/Patchwork/pull/136)

### Changed

- The chat composer now matches the Orchestrator page: a rounded pill with a + button for attaching files or a folder, and a round send button. The formatting buttons are now one Format menu under it, a one-line draft shows in larger text, and the field's border is stronger while it has focus. The Compact chip shows how full the context is as a ring; hover it to see how many tokens are used before the chat compacts. by [PolarisPyra in #135](https://github.com/PolarisPyra/Patchwork/pull/135)

</details>

## [26.11.79] - 2026-11-15

**26.11.79** · 2 changes from 1 contributor

- **Chat text selection.** Select text in chat reliably, including when dragging past the top or bottom, and copy with Ctrl+C

<details>
<summary>Full changelog</summary>

### Changed

- In the Orchestrator, a request aimed at a project now reads "New task in <project>" on its chip and in the @ list, instead of "New chat". A request split across several projects reads "New tasks". by [PolarisPyra in #133](https://github.com/PolarisPyra/Patchwork/pull/133)

### Fixed

- Dragging to select text in a chat sometimes stopped partway or froze once the chat scrolled past where the drag began, and letting go of the mouse outside the window could leave the chat scrolling up on its own. The selection now keeps up with the drag through the whole chat, scrolls up or down when you drag past the top or bottom, and ends when you let go. Ctrl+C copies the selected chat text even when the chat box has focus and nothing in it is selected. by [PolarisPyra in #134](https://github.com/PolarisPyra/Patchwork/pull/134)

</details>

## [26.11.78] - 2026-11-15

**26.11.78** · 5 changes from 1 contributor

- **Control where requests go.** Pick a project for new requests or pin a project or chat with @.
- **Clear all requests.** Clears all requests on the Orchestrator page with a single button.

<details>
<summary>Full changelog</summary>

### Added

- A Clear all button above the cards on the Orchestrator page removes every request listed there. by [PolarisPyra in #129](https://github.com/PolarisPyra/Patchwork/pull/129)

### Changed

- The Orchestrator page no longer guesses where a request should go while you type. A request now starts a new chat in the project picked under the request field, or goes to the project or chat you pin with @. by [PolarisPyra in #127](https://github.com/PolarisPyra/Patchwork/pull/127)
- Clicking a card on the Orchestrator page opens its chat read-only, with the sidebar closed and a bar at the bottom that leads back to the Orchestrator. You reply from the Orchestrator's request field. A chat that asks you a question still opens with its chat box. by [PolarisPyra in #128](https://github.com/PolarisPyra/Patchwork/pull/128)
- The status mark on an Orchestrator card sits centered beside both of the card's lines, where it used to sit beside the first line only. by [PolarisPyra in #130](https://github.com/PolarisPyra/Patchwork/pull/130)
- Chat backgrounds are dimmed less. A picture is now dimmed as much as on the Orchestrator page, and ready-made, butterfly and animated backgrounds are not dimmed. by [PolarisPyra in #131](https://github.com/PolarisPyra/Patchwork/pull/131)

</details>

## [26.11.77] - 2026-11-15

**26.11.77** · 1 change from 1 contributor

- **Orchestrator default project.** Choose a default project for Orchestrator requests that don't specify one

<details>
<summary>Full changelog</summary>

### Added

- The Orchestrator page has a project menu at the right, under the request box, and a request that doesn't name a project starts its chat in the project picked there instead of in no project. Until you pick one, it uses the project open in the sidebar. by [PolarisPyra in #126](https://github.com/PolarisPyra/Patchwork/pull/126)

</details>

## [26.11.76] - 2026-11-15

**26.11.76** · 1 change from 1 contributor

- **Night Sky background fixed.** The Night Sky background now shows only stars and occasional shooting stars instead of stray v letters.

<details>
<summary>Full changelog</summary>

### Fixed

- The Night Sky background drew rows of the letter "v" across the top of the window. It now shows only the stars and the occasional shooting star. by [PolarisPyra in #125](https://github.com/PolarisPyra/Patchwork/pull/125)

</details>

## [26.11.75] - 2026-11-15

**26.11.75** · 2 changes from 1 contributor

- **Orchestrator chat cards.** Each Orchestrator chat now appears on only one card, and cards with no chats are removed

<details>
<summary>Full changelog</summary>

### Changed

- The Orchestrator icon in the activity bar stays highlighted while the Orchestrator page is open, with its task list open or closed. Before, closing the task list turned the highlight off while you were still on the page. by [PolarisPyra in #123](https://github.com/PolarisPyra/Patchwork/pull/123)

### Fixed

- When several Orchestrator requests went to the same chat, that chat showed up on more than one card. It now shows only on the card of the newest request sent to it, whatever order the answers come back in, and a card left with no chats is removed from the page. by [PolarisPyra in #124](https://github.com/PolarisPyra/Patchwork/pull/124)

</details>

## [26.11.74] - 2026-11-15

**26.11.74** · 3 changes from 1 contributor

- **Night Sky theme and background.** Choose a Night Sky theme and twinkling stars background from Settings.
- **Attach files to Orchestrator requests.** Drop files, folders, and pictures on the Orchestrator request field to attach them to chats it starts or goes to.

<details>
<summary>Full changelog</summary>

### Added

- A Night Sky theme and background, with a dark blue sky and twinkling stars, in Settings → Themes and Settings → Backgrounds. by [PolarisPyra in #121](https://github.com/PolarisPyra/Patchwork/pull/121)
- You can drop files, folders and pictures on the request field of the Orchestrator page. They are listed under the field, each with a button to remove it, and are sent with the request to every chat it starts or goes to. by [PolarisPyra in #119](https://github.com/PolarisPyra/Patchwork/pull/119)

### Fixed

- A card on the Orchestrator page grew and shrank while its chat was working, as the line under the request came and went between steps. The card now keeps the same height while the chat works. by [PolarisPyra in #120](https://github.com/PolarisPyra/Patchwork/pull/120)

</details>

## [26.11.73] - 2026-11-14

**26.11.73** · 17 changes from 1 contributor

- **Orchestrator page.** Describe a task and where it belongs, and the Orchestrator starts a chat in that project or sends it to the chat you named, while you stay on the page. Each chat it starts shows as a card, and you can pin a project with @ and pick the model and effort.
- **Theme customization.** Customize app colors, fonts, code themes, and import or export schemes, with AI generation options.
- **Custom backgrounds.** Set or generate backgrounds for chats and Orchestrator, with shared choices and model pickers.
- **Settings search.** Search settings and open the matching pane directly, with a shorter, grouped list.
- **Interface settings.** Set app-wide font, text size, and row spacing from searchable font lists.

<details>
<summary>Full changelog</summary>

### Added

- An Orchestrator page, opened with the butterfly icon at the top of the icon bar on the left and shown when the app starts. Write what you want done and where, such as "fix the login bug in patchwork", and it starts a chat in that project or sends the message to the chat you named, while you stay on the page. Your requests are listed under the box with the chat each one went to, and the task list sits beside the page. by [PolarisPyra in #91](https://github.com/PolarisPyra/Patchwork/pull/91)
- Space now opens and closes the sidebar while nothing has the focus, for example after you click a chat's messages. The mouse pointer stays visible when you press it. by [PolarisPyra in #96](https://github.com/PolarisPyra/Patchwork/pull/96)
- Settings → Themes picks the app's color scheme, with a separate one for light and for dark when matching the system, along with code colors, the chat font and text size, and an animated background for the Orchestrator page. The Orchestrator page now shows the chats it started as cards, says where a request will go before you send it, and lets you pin a project or chat with @. by [PolarisPyra in #98](https://github.com/PolarisPyra/Patchwork/pull/98)
- Settings → Themes can now export a color scheme with its background as one file and import one with a button or by dropping it on the page, and a base16 scheme imports as a code theme. A picture behind the Orchestrator page can be dimmed, resized and blurred, a theme can set its own background, fonts and corner rounding, and a theme's card warns when its text is hard to read. A theme file now applies as soon as it is saved, and one that cannot be read is named at the top of the page with the reason. by [PolarisPyra in #101](https://github.com/PolarisPyra/Patchwork/pull/101)
- The Orchestrator page has a model picker and an effort picker under the request field. The chats a request starts use the agent, model and effort picked there. by [PolarisPyra in #102](https://github.com/PolarisPyra/Patchwork/pull/102)
- Settings has two new pages beside Themes: Interface and Backgrounds. Interface sets how much room rows take, the chat text size, and the fonts of the app, of code and of chats, each picked from a searchable list of the fonts installed on your computer, and Backgrounds holds the Orchestrator and chat backgrounds, where a picture can now be blurred or tiled. Themes gains an editor for a color scheme's colors, an accent that applies to every color scheme, switching between light and dark by the clock or the sun, and importing theme files made for other editors, and Settings → Projects can give each project its own color scheme and accent. by [PolarisPyra in #106](https://github.com/PolarisPyra/Patchwork/pull/106)
- Settings → Backgrounds can make a chat background from a description. Type what you want under Chat background and press Generate: a chat draws it, and the picture joins the grid and shows behind every chat. by [PolarisPyra in #110](https://github.com/PolarisPyra/Patchwork/pull/110)
- Chats and the Orchestrator now pick from the same backgrounds. A ready-made one, the butterfly, an animated background or your own picture can be set for either, in Settings → Backgrounds or in a chat's background picker. Right-click a theme or a background you added to delete it. Theme and background changes are written to themes.log, which has its own level under Logs in Settings → General. by [PolarisPyra in #111](https://github.com/PolarisPyra/Patchwork/pull/111)
- The two generators in Settings → Backgrounds now have pickers for the model that writes a background and its effort, and for the agent when more than one is connected. Both generators share the choice, and it is kept between launches. by [PolarisPyra in #114](https://github.com/PolarisPyra/Patchwork/pull/114)
- The color scheme and code theme generators in Settings → Themes now have the same pickers as the background generators: the model that writes the theme, its effort, and the agent when more than one is connected. All four generators share one choice. by [PolarisPyra in #115](https://github.com/PolarisPyra/Patchwork/pull/115)

### Changed

- A tall queued message keeps its Edit, Steer and Remove buttons at the top right, next to its first line, instead of lower down the message. The queued messages list also shows a scrollbar you can drag once it grows past about four rows. by [PolarisPyra in #90](https://github.com/PolarisPyra/Patchwork/pull/90)
- Settings → Interface now has one Font and one Text size for the whole app, chats included, where it had separate app, code and chat fonts and a text size for chats only. Code keeps its fixed-width font. In Settings → Themes, a code theme can be written from a description, and each grid ends in a tile that adds a theme. by [PolarisPyra in #108](https://github.com/PolarisPyra/Patchwork/pull/108)
- The Settings list is shorter and has a search at the top. Related panes share one entry that opens to show them, such as Updates under General and MCP Servers under Extensions, and it stays open until you click it shut. The Chat settings are now in General. Typing in the search lists the settings that match, the arrow keys move through them, and Enter opens the pane that holds the one highlighted. In Settings → Projects the Checks switches now line up, and the app icons in Settings → General fit the pane. by [PolarisPyra in #112](https://github.com/PolarisPyra/Patchwork/pull/112)
- The chat background choices in Settings → Backgrounds now look like the Orchestrator's. Each is a card with its name under the picture, the two grids list them in the same order, and both end in an Add background card. A chat's own background picker shows the same cards. by [PolarisPyra in #113](https://github.com/PolarisPyra/Patchwork/pull/113)
- Choosing a setting in the Settings search now scrolls its pane to that setting, instead of opening the pane at the top. by [PolarisPyra in #118](https://github.com/PolarisPyra/Patchwork/pull/118)
- When a theme or background card's name is too long to fit, hovering it shows the whole name. by [PolarisPyra in #117](https://github.com/PolarisPyra/Patchwork/pull/117)

### Fixed

- In a chat message, inline code that wrapped onto a second line left an empty shaded box at the end of the first line, or shaded that line all the way to its edge. The shading now covers only the code on each line. by [PolarisPyra in #95](https://github.com/PolarisPyra/Patchwork/pull/95)

</details>

## [26.11.72] - 2026-11-14

**26.11.72** · 4 changes from 1 contributor

- **Clickable links in chat.** Web addresses in chat now open in your browser when clicked, with options to open or copy the link.
- **Working scrollbars.** Scrollbars now respond to mouse dragging and clicking the track in chat, sidebar, settings, and command palette.
- **Open subagent threads from Lineage card.** Clicking a subagent in the Lineage card now opens its thread.
- **Back and forward between chats.** Navigate between chats with mouse side buttons or Alt+Left and Alt+Right, with a back button in subagent threads.

<details>
<summary>Full changelog</summary>

### Added

- Go back and forward between chats with your mouse's side buttons or Alt+Left and Alt+Right, as in a browser. A subagent's thread has a back button in the bar at its bottom, and the keys can be changed in Settings → Shortcuts. by [PolarisPyra in #88](https://github.com/PolarisPyra/Patchwork/pull/88)

### Fixed

- Clicking a link in a chat did nothing, and web addresses typed as plain text, in your messages or in replies, showed as ordinary text. Every web address in a chat now shows as a link that opens in your browser when clicked. Right-clicking a link offers Open link and Copy link. by [PolarisPyra in #85](https://github.com/PolarisPyra/Patchwork/pull/85)
- Scrollbars showed how far you had scrolled but did not respond to the mouse. You can now drag the thumb, or press the track above or below it to jump there, in a chat, the sidebar, Settings and the command palette. by [PolarisPyra in #86](https://github.com/PolarisPyra/Patchwork/pull/86)
- Subagents in the Lineage card at the top right of a chat couldn't be opened, unlike their cards in the chat. Clicking one now opens its thread. by [PolarisPyra in #87](https://github.com/PolarisPyra/Patchwork/pull/87)

</details>

## [26.11.71] - 2026-11-14

**26.11.71** · 1 change from 1 contributor

- **Agent picker alignment in Granular chat settings.** The agent picker now shows an Agent label and lines up with Model and Effort

<details>
<summary>Full changelog</summary>

### Changed

- In Granular chat settings, the agent picker at the top of each panel now sits beside an "Agent" label and lines up with Model and Effort, like the sub agents picker. by [PolarisPyra in #84](https://github.com/PolarisPyra/Patchwork/pull/84)

</details>

## [26.11.70] - 2026-11-14

**26.11.70** · 1 change from 1 contributor

- **Release highlights in Settings → Updates.** Settings → Updates now lists a release's changes under its highlights, up to ten, with a Read more link.

<details>
<summary>Full changelog</summary>

### Changed

- Settings → Updates now lists a release's changes under its highlights, up to ten of them, with a Read more link to the release's page when there are more. A release with no highlights used to show only its count of changes. by [PolarisPyra in #82](https://github.com/PolarisPyra/Patchwork/pull/82)

</details>

## [26.11.69] - 2026-11-14

**26.11.69** · 1 change from 1 contributor

<details>
<summary>Full changelog</summary>

### Fixed

- Clicking Restart, Download or the close button on the update card at the top right of a chat also clicked "Open in editor" underneath it, so an editor opened. A click on the card now stays on the card. by [PolarisPyra in #81](https://github.com/PolarisPyra/Patchwork/pull/81)

</details>

## [26.11.68] - 2026-11-14

**26.11.68** · 1 change from 1 contributor

- **Background sub agents.** Start a sub agent in the background and keep working until you need its answer

<details>
<summary>Full changelog</summary>

### Fixed

- In chats on an API provider's model, the agent stopped working while a sub agent it had started was running, and only carried on once the sub agent finished. It can now start a sub agent in the background, keep working, and collect the sub agent's answer when it needs it. by [PolarisPyra in #80](https://github.com/PolarisPyra/Patchwork/pull/80)

</details>

## [26.11.67] - 2026-11-13

**26.11.67** · 7 changes from 1 contributor

- **Reviewer for granular chats.** Assign a reviewer agent and model to granular chats, and see its verdict after file-changing replies.
- **Agent-to-agent chats.** Let an agent start a chat with another agent in the same project to hand off work and collect results.
- **Android device tools and agent access.** Manage Android emulators and phones, including screen mirroring, Wi-Fi pairing, and agent permissions to interact.
- **Simplified device setup.** Add SSH devices by entering name, address, and user instead of editing SSH config manually.

<details>
<summary>Full changelog</summary>

### Added

- Granular chats can have a reviewer. Pick an agent and model under Reviewer in a chat's granular settings, and after each reply that changes files, that agent reads the changes and shows its verdict in a card under the reply, with a button that opens its chat. Agent, Reviewer and Fallback are now stacked rows in the granular settings, and Settings → Chat can turn reviews off for every chat. by [PolarisPyra in #71](https://github.com/PolarisPyra/Patchwork/pull/71)
- An agent can start a chat on any agent in the same project, send it messages and wait for its reply, so one chat can hand work to others and collect the results. Chats started this way show in the sidebar, and Settings → Chat can turn this off. by [PolarisPyra in #72](https://github.com/PolarisPyra/Patchwork/pull/72)
- The Android devices panel now shows the app's log, reloads Flutter and Expo apps when you save a file, lets you pick a build variant, and shows a connected phone's screen as well as an emulator's. You can also pair a phone over Wi-Fi, install an APK by dropping it on the panel, save and load emulator states, and rotate the emulator or set its location and network speed. With Settings → Permissions → Android devices turned on, agents can run the app, look at the screen, tap, swipe, type and read the log. by [PolarisPyra in #76](https://github.com/PolarisPyra/Patchwork/pull/76)

### Changed

- Settings → SSH is now Settings → Devices, and the Devices button above the Settings cog in the sidebar is gone. In place of the button that opened ~/.ssh/config, Add device asks for a name, address and user, and Save adds the device to your SSH config, creating the file if there is none. by [PolarisPyra in #73](https://github.com/PolarisPyra/Patchwork/pull/73)

### Fixed

- Renaming a chat with a long name wrapped it onto a second line that spilled out of the rename box. Long names now stay on one line and scroll to keep the cursor in view, as they do in every other one-line text box. by [PolarisPyra in #75](https://github.com/PolarisPyra/Patchwork/pull/75)
- Early-access Claude models such as Mythos 5.2 were listed under Legacy models in the model picker. Only models that a newer version replaces are listed there now. by [PolarisPyra in #78](https://github.com/PolarisPyra/Patchwork/pull/78)
- In a long chat the scrollbar jumped and changed size as you scrolled, and in a narrow chat the turn timeline covered the end of messages. The scrollbar now moves steadily and matches the one in Settings, and messages end before the timeline. by [PolarisPyra in #77](https://github.com/PolarisPyra/Patchwork/pull/77)

</details>

## [26.11.66] - 2026-11-13

**26.11.66** · 14 changes from 1 contributor

- **Computer use tools for API chats.** API chats now get computer use tools when enabled in Settings, and calls error when disabled.
- **Keyboard-accessible approval menus.** Menus on approval cards, banners, and plans can be reached with Tab and activated with Enter or Space.
- **Sorting folders and sidebar keyboard access.** Folders named after agents no longer trigger Undo, and sidebar row buttons can be reached with the keyboard.
- **Correct test command after replies.** Go, Elixir, and Makefile projects now run their own test command instead of pytest.
- **Plan mode blocks editing calls.** In plan mode, API chats that call editing tools now get an error instead of changing files.
- **SSH hooks work in OpenCode.** Hooks that check tool calls before they run now run on the host for OpenCode SSH projects.

<details>
<summary>Full changelog</summary>

### Fixed

- A folder you named after an agent, such as Claude, counted as one of the folders made by sorting tasks by provider, so it showed the Undo button and Undo emptied it. Only folders made by sorting count now, and folders sorted before this update no longer offer Undo. The buttons on a project's row in the sidebar can now also be reached with the keyboard and read by screen readers. by [PolarisPyra in #59](https://github.com/PolarisPyra/Patchwork/pull/59)
- In Antigravity, OpenCode and API chats, closing a goal's banner left a "Stop the current goal." message in the chat and counted it as a turn. That message is now hidden, as it is in Claude and Codex chats. by [PolarisPyra in #58](https://github.com/PolarisPyra/Patchwork/pull/58)
- In a Go, Elixir or Makefile project with a tests folder, the checks after a reply ran pytest and marked the reply as failed. They now run the project's own test command and use pytest only when nothing else matches. by [PolarisPyra in #55](https://github.com/PolarisPyra/Patchwork/pull/55)
- The menus on approval cards, the approval banner and proposed plans could not be used from the keyboard. Their items can now be reached with Tab and chosen with Enter or Space, and Escape closes the menu. by [PolarisPyra in #66](https://github.com/PolarisPyra/Patchwork/pull/66)
- When reading the open chat failed, Patchwork closed it without saying why. The chat now stays open and the error goes to the log. by [PolarisPyra in #65](https://github.com/PolarisPyra/Patchwork/pull/65)
- In plan mode, an API chat could still edit files if the model called an editing tool anyway. A call to a tool the turn was not given now returns an error to the model instead of running. by [PolarisPyra in #57](https://github.com/PolarisPyra/Patchwork/pull/57)
- Settings → Extensions → Hooks showed an empty Folder row when no folder of your own was set, beside an Open button that opened the default folder. The row now shows the default folder's path. by [PolarisPyra in #61](https://github.com/PolarisPyra/Patchwork/pull/61)
- API chats never got the tools for computer use, even with computer use turned on in Settings → Permissions. They now get them, and while computer use is off a call to them returns an error instead of acting. by [PolarisPyra in #56](https://github.com/PolarisPyra/Patchwork/pull/56)
- When two parts of Patchwork asked for a provider's usage at the same moment, both called the provider, which could run into its rate limit. Patchwork now makes one call at a time, and a second request meanwhile gets the last numbers it has. by [PolarisPyra in #64](https://github.com/PolarisPyra/Patchwork/pull/64)
- In OpenCode chats on SSH projects, hooks that check a tool call before it runs could not start, so the call went ahead even when the hook would have refused it. These hooks now run on the host, in the project folder. by [PolarisPyra in #54](https://github.com/PolarisPyra/Patchwork/pull/54)

### Removed

- The onboarding steps no longer show a line of helper text beside the buttons at the bottom. by [PolarisPyra in #63](https://github.com/PolarisPyra/Patchwork/pull/63)
- Settings → Shortcuts listed five shortcuts that did nothing when pressed: New task here, Jump to the composer, Toggle sidebar, Quote in reply and Remove selected. They are gone from the list. by [PolarisPyra in #62](https://github.com/PolarisPyra/Patchwork/pull/62)

### Security

- On SSH projects, counting a file's changed lines and creating a folder could reach outside the project folder on the host. Both now stay inside it, like every other file request. by [PolarisPyra in #53](https://github.com/PolarisPyra/Patchwork/pull/53)
- Patchwork's own log file, and the log export that includes it, could hold API keys and tokens as they were written, and the chat report could include secret values from Settings → Terminal. Secrets are now replaced in both before anything is saved, and the export now writes your home folder as ~ instead of its full path. by [PolarisPyra in #52](https://github.com/PolarisPyra/Patchwork/pull/52)

</details>

## [26.11.65] - 2026-11-13

**26.11.65** · 3 changes from 1 contributor

- **Remote terminals from machine menu.** Pick an SSH host to see and open terminals on that host in its home folder.
- **Agent run controls.** Set step and token limits, continue after stops, stop immediately keeping partial work, and delegate to a subagent.

<details>
<summary>Full changelog</summary>

### Added

- Settings → Chat holds the chat options that were under General, and two new ones for Patchwork's own agent: it stops after 200 steps of tool calls unless you turn that off, and you can cap the tokens one turn may use at 1, 5, 20 or 50 million. Send a message to carry on after either stop. The agent can also hand work to a sub agent, which runs on itself or on the agent the chat's sub agents are set to, and the stop button ends its reply at once, keeping what it had written and what its tool calls did.

### Changed

- The terminal now follows the machine picked in the header's machine menu. Picking an SSH host shows the terminals on that host, and opens one in its home folder when it has none; picking this computer brings its own terminals back. Terminal tabs on a host are named after it, and the "New terminal in a shell" menu is hidden there, since a host always starts your login shell.
- The update notes and Settings → Updates show a release's highlights. The full list of changes is on the release page.

</details>

## [26.11.64] - 2026-11-13

### Changed

- Settings → Hooks now uses the word hooks throughout, and the folder that holds them is named hooks instead of plugins. An existing plugins folder is renamed the first time this version starts. Hooks that run before a tool call now also apply to OpenCode chats.
- Buttons that only appeared on hover, such as archive in the sidebar and the actions on a Changes row, now also appear when reached with the Tab key. Escape in a Settings form closes only that form, and error messages in Settings are announced by screen readers.

### Fixed

- For a project in a subfolder of its repository, Changes listed the whole repository's files with wrong names and line counts, and reverting a file failed. Changes now lists only the project's files, and reverting works.
- With two copies of Patchwork open, one copy could receive the other's tool calls and approval requests, and starting the second paused the first one's running goals. Each copy now handles its own chats.
- When a reply had to restart and the restart failed, the reply disappeared, and a goal was dropped when its turn could not start. The reply now stays with its error, and the goal waits to be resumed.
- While a question from the agent was showing, typing a digit or pressing Enter in a message already begun answered the question instead of going to the message, and the suggestions in an empty chat did nothing when clicked. Those keys now go to the message, and clicking a suggestion fills the chat box.

### Security

- Permission rules now read the command inside sudo, env, timeout and xargs, and a rule for git push also covers git run from another folder. A deny or ask rule for a file also applies when a command writes to that file with a redirect.

## [26.11.63] - 2026-11-13

### Fixed

- On Windows, the taskbar, the title bar and Explorer showed the generic Windows app icon for Patchwork. They now show the Patchwork logo.

## [26.11.62] - 2026-11-13

### Changed

- Working on an SSH host is much faster. In the Add a project browser, a host's folders appear almost at once, and a folder you opened before shows immediately while Patchwork checks it for changes. Patchwork also remembers each host between runs, so the first folder after starting it appears quickly too; the refresh button in Devices makes it ask each host about itself anew.

## [26.11.61] - 2026-11-13

### Changed

- The project menu at the top left of the window is now a machine menu. It shows which computer or SSH host you are working on, with an icon for a desktop or a laptop, and picking a different one switches the sidebar to that machine's projects and chats. Adding a project opens its folder browser on the picked machine.

## [26.11.60] - 2026-11-13

### Added

- Add Project can now open a folder on an SSH host from ~/.ssh/config, whether it runs Linux, macOS or Windows. Chats, the terminal, checkpoints, checks and scheduled tasks work in that project as they do on this computer. The first time Patchwork connects to a host, it copies a helper program there.
- Setup's "Where tasks run" step lists each SSH host from your SSH config next to This computer. Pick one and Add Project opens on that host's folders. With no hosts, a greyed "No remote devices available" row takes the place of "Remote device, Coming soon".
- The activity bar has a Devices view, just above the Settings button. It lists this computer and every SSH host in your SSH config, each with a desktop or laptop icon depending on what the machine reports, or a drive icon for a server or a host that can't be reached. If you have no SSH hosts, a greyed row says so. Click a device to open Add Project on its folders.

### Fixed

- On Windows, project folders were shown and saved with a \\?\ prefix, as in \\?\C:\Users\Name. They now read C:\Users\Name, and folders added earlier lose the prefix the next time Patchwork starts.
- In setup's project list, the checked project could not be unchecked. Clicking it now clears the check.

## [26.11.59] - 2026-11-12

### Changed

- Very long chats are much faster. Opening a chat with tens of thousands of items, scrolling it, sending a message and receiving a reply used to slow down as the chat grew, and now take about the same time at any length. The sidebar's list of chats also refreshes faster.

## [26.11.58] - 2026-11-12

### Fixed

- While a reply was being written, its text could lose its first letter, or a paragraph could clear and carry on without its opening words, most often while another chat was busy. The reply now stays whole as it streams.

## [26.11.57] - 2026-11-12

### Fixed

- Claude chats waited until the model's context was nearly full before compacting, which used up the usage limit much faster. The choice labelled Default in Settings → AI Tokenomics compacted only when the context was full, and 200k was not on the list. That choice is now called When full, 200k is on the list there and in the chat's Compact at menu, and a Claude setting left on the old Default moves to 200k.
- Selecting text in chat now highlights inline code too. The grey background of code spans used to cover the selection, so it looked like they could not be selected or copied. Inline code now sits in a rounded grey box drawn behind the selection.

## [26.11.56] - 2026-11-12

### Changed

- The "Always allow" choice on a command approval now works for commands that run a for or if loop, set a logging or colour setting first, or save their output to a file. Saving to a file follows your edit rules for that file, so an allowed command still asks before it writes somewhere you haven't allowed edits.

### Fixed

- An MCP server that failed to start, for example because its first download was slow, is tried again after a short wait. Before, it stayed broken until you changed its settings.
- A running reply now says when the agent is retrying a request or has printed nothing for a few minutes, so a stuck command no longer looks like a frozen app, and a turn whose agent has quit ends with its error instead of staying on Working. The compacting indicator stops once compaction finishes, and Codex errors about signing in, usage limits or a full conversation say what to do. The output token count in a chat's usage line now shows Claude's real total.

### Removed

- Patchwork no longer has its own check that refused shell commands waiting with no time limit. Settings → Hooks now shows an example plugin to copy if you want a check like it, and a plugin that still names the old check is listed there but does nothing.

## [26.11.55] - 2026-11-12

### Fixed

- Scrolling down in a file's change preview now moves straight down. Before, the mouse wheel also pushed the lines sideways, so the view drifted diagonally.

## [26.11.54] - 2026-11-12

### Fixed

- Claude chats in Patchwork now use up your Claude plan's 5-hour limit at the same rate as Claude Code in the terminal. Before, Claude marked every Patchwork session as an SDK app, and Anthropic counts SDK usage against the 5-hour limit about twice as fast for the same work, so you could hit the limit far sooner than in the terminal. Chat titles and image descriptions that Patchwork asks Claude for are counted the same way now too.

## [26.11.53] - 2026-11-12

### Changed

- Files, folders and pictures are attached only when dropped on the chat box. Dragging them over the rest of the chat no longer lights the box up or attaches them.

## [26.11.52] - 2026-11-12

### Fixed

- Dragging a picture or file onto a chat no longer closes Patchwork. The file is attached to the chat box, as it already was when pasted.

## [26.11.51] - 2026-11-12

### Changed

- In Android projects, the Android devices button now floats beside the search button over the chat instead of sitting next to the version number in the header.
- The Android devices panel no longer closes when you switch to a chat in another project. It hides there and is back as you left it when you return to the Android project.
- In sent messages, commands, skills, agents and file mentions now show as rounded chips with room inside them and a clear gap from the words beside them. Before, their colour ran tight to the letters and touched the next word.

### Fixed

- The previous, next and close buttons in Find in chat no longer touch the top and bottom of the field when highlighted.
- The Delete key no longer archives the open chat when nothing is selected; it now acts only on a chat row you have just clicked, picked with Ctrl or Shift, or opened the menu of. Files, folders and pictures dropped anywhere on the chat now attach to the message, and the chat box lights up as soon as you drag over the chat. Before, only a drop right on the chat box counted, and one just off it was lost.
- In the chat box, right-clicking anywhere in the text area opens Paste, picking a command partway through a message no longer erases what you wrote, and pressing Up brings back a sent message's pictures and files along with its text. Files attached while answering an agent's question now go with the answer, the bullet button takes the bullet off when pressed again, and the model, effort and access menus close on Tab and no longer leave the keyboard stuck after a click outside them. Every model in the model list can be reached with Tab, the queue or steer menu checks the option the Send button will use, and with a plan ready the Send button implements it just as Enter does.

## [26.11.50] - 2026-11-12

### Added

- When you start a new chat in a project that has no default chat settings yet, the Granular chat settings card now has a Make default button. It saves the card's settings as what the project's new chats start with, so later chats there skip the card.

### Changed

- The Android devices panel now shows a running emulator's screen inside Patchwork, in a phone's frame, instead of in a window of its own. You can tap, swipe, scroll and type on it, press its power and volume keys on the frame's side, and use Back, Home and Overview under it. Each device in the list now has its own play button, which starts the device if needed and runs the app on it, so the panel's Run button is gone. Running the app no longer opens the terminal: the build runs in a terminal tab you can open yourself, and if it fails, the panel shows the error. An emulator you stop no longer shows up as an offline connected device while it shuts down.
- Undoing to an earlier message, or forking from a reply, in a Claude chat now continues Claude's own conversation from that reply instead of starting over from a plain-text copy of the chat. Claude keeps everything it read and ran up to that point, and the next message reuses the cached context, so it uses far fewer tokens and doesn't read the same files again. Replies from before this update, and other agents, still get the copy.

### Fixed

- While Claude compacts a chat's context, the chat now shows a spinner with Compacting context until it is done. Before, it said Context compacted twice while compaction was still running, under a Working timer. The reply under a /compact no longer repeats the divider.

## [26.11.49] - 2026-11-11

### Added

- Granular chat settings now have an Agent choice under Sub agents, so a chat can plan on one provider and hand its sub agents' work to another, for example Claude Code with sub agents on an API provider's model. Each sub agent shows as a card in the chat that opens its own transcript, and can be stopped from there. Chats on Claude Code, Codex and OpenCode can hand work over this way.
- When the open project is a Flutter, React Native, Expo, Kotlin Multiplatform or Android app, a phone button beside the version number opens the Android devices panel beside the chat. It lists your virtual devices and connected phones, starts, stops, cold boots, wipes and deletes emulators, creates a device from a hardware profile and a system image (downloading the image first if it isn't installed), and runs the app on the device you pick in a terminal tab. It finds the Android SDK on its own, says what is missing and how to fix it, and remembers the device you picked for each project.

### Fixed

- The sidebar's right-click menu now takes the keyboard when it opens, so Escape closes it and the arrow keys and Enter work in it. The Delete key, listed in Settings → Shortcuts, now does what it says: it archives the chat whose menu is open, the picked chats, or the open chat, and deletes an archived chat once you confirm. It does nothing while you type in a text field or a dialog is open.

## [26.11.48] - 2026-11-11

## [26.11.47] - 2026-11-11

## [26.11.46] - 2026-11-11

### Added

- Settings → MCP Servers now shows when Claude Code is signed in to one of its servers: the card reads "Signed in" instead of "Signs in", and the server's page says "signed in to Claude Code" beside its config file.

### Fixed

- Settings → MCP Servers draws the marks of Claude Code's and Codex's servers in black on their white circle, so they show up in the OLED theme, which had drawn them white on white. A server's status text, such as Not approved or Signed in, now ends where its tool count does instead of starting further left in the row.

## [26.11.45] - 2026-11-11

### Added

- A message you send while a chat waits to resume on a usage limit now waits in the chat's queue and goes once the resumed reply has finished. Before, it started a new reply and the chat stopped waiting.

### Changed

- Starring, pinning, renaming, archiving and moving chats in the sidebar no longer pause the window while they save, and the sidebar updates with far less work while agents are busy.

### Fixed

- Resizing the window is smooth again with a file's diff open beside the chat and many changed files in Source Control. Both now draw only the lines on screen, where before every line was laid out again on each frame.
- Usage limit warnings no longer stay on a chat once the limit has reset or the agent has replied again. Retries that only repeated the warning are removed, and the reply that was cut off keeps its work without the red box.
- After you cancel Resume when the limit resets, the button comes back so you can turn it on again, including after a restart.
- A chat can no longer end up with two agents working at once when a message arrives while it is moving to its fallback agent or resuming.
- Removing a project now stops the agents of its chats and clears what they left behind, as deleting a single chat does.
- When an agent that was handed the conversation fails before it starts, the next message hands it the conversation again instead of starting from nothing.
- Apply to all chats in a project's granular settings now changes every chat it can and says how many it could not, instead of stopping at the first.
- The low memory message now shows for each agent the system stops at once, and no longer when a command run for an agent is the one that ran out.

### Security

- Ask and Deny rules in Settings → Permissions now also cover commands run through timeout, setsid, find with exec and similar wrappers, and code handed to Python, Node, Perl, Ruby and other interpreters on the command line when that code runs the command the rule names.
- File rules in Settings → Permissions now follow a link in a path the way the system does, so a link inside a project can no longer make a file outside it look covered.
- Patchwork's logs are now readable only by you, and its local connection for agents' tools drops connections that do not identify themselves in time.

## [26.11.44] - 2026-11-11

### Added

- Settings → General has a new Granular chats switch. With it on, a new chat asks which agent, model and effort it runs with, which agent takes over when the first runs out of usage, and what each of them runs its sub agents on. A chat's right-click menu has Granular settings to change them later.
- With granular chats on, a project's right-click menu has Granular settings too. Make default there gives the picks to the project's new chats, which then start without asking, and Apply to all chats gives them to every chat already in it as well.
- When a granular chat's agent runs out of usage in the middle of a reply, the chat moves to its fallback, which is given the conversation and carries on. Sub agent picks are offered for Claude Code and Codex, the two that can be told what to run theirs on.

### Fixed

- Starting a second Patchwork on a copy of the first one's data no longer stops the chats the first is working on. Before, it took their agents for ones left behind by a crash and ended them mid-reply.
- A reply whose agent is killed now says the system ran low on memory only when the system reports that it was. Before, it said so whenever an agent was killed, whatever killed it.

## [26.11.43] - 2026-11-10

### Added

- Text boxes now undo and redo with Ctrl+Z and Ctrl+Shift+Z (or Ctrl+Y), move and delete by word with Ctrl+Left, Ctrl+Right, Ctrl+Backspace and Ctrl+Delete, select to the line's start or end with Shift+Home and Shift+End, jump to the start or end with Ctrl+Home and Ctrl+End, and move by a box's height with Page Up and Page Down. In the chat box, Up on the first line brings back the chat's earlier messages, newest first, and Down on the last line steps back to what you were writing.
- The chat box now styles Markdown as you type: bold, italic, code, struck-through text and headings show their look, with the marks that make them dimmed but still there.

### Changed

- Selecting text in a reply now highlights list bullets and numbers with their items, fills the space between selected paragraphs, and scrolls the chat when you drag past its top or bottom.

### Fixed

- Pressing Shift+Enter, or typing, at the bottom of a full chat box now scrolls it so the new line shows. Before, the box stayed put and the line was hidden below it.

## [26.11.42] - 2026-11-10

### Fixed

- Dropping a folder on the project list in the sidebar now adds it as a project and opens it. The list lights up while you hold folders over it, and you can drop several at once. Before, nothing happened.

## [26.11.41] - 2026-11-10

### Changed

- You can now queue as many messages as you like while a reply runs; before, only one could wait. The strip above the chat box shows a row for each, oldest first, with its own Edit, Steer and Remove buttons, and they are all sent together when the reply ends.
- Each chat now keeps its own unsent message. Opening another chat, or starting a new one, no longer carries over what you were writing: the chat box shows that chat's own text and attachments, and yours are back when you return.

### Fixed

- Patchwork no longer closes when you save an edit to a queued message, or press Alt+Up to edit the latest one. Editing a queued message now also brings its attachments into the chat box, so you can add or remove pictures and files before saving.
- Editing a queued message no longer fails with "That message has already been promoted" when the message was queued before the reply now running started, such as after pressing Stop or restarting Patchwork. The Steer button on such a message works too.

## [26.11.40] - 2026-11-10

### Fixed

- A picture sent with a message, or with a steer, no longer hides behind the message's text: the text now sits below it. Small pictures show at their own size instead of being blown up, so they stay sharp, and larger ones shrink to fit with their shape kept.
- Copying text selected in a chat now keeps a list's numbers and bullets, with nested items indented, and a table pastes as rows with its cells side by side. A drag can also start on a list's number or bullet. Before, the numbers and bullets were left out and each table cell went on its own line.

## [26.11.39] - 2026-11-10

### Changed

- The usage popup has a new layout. The agent's name, plan and the Refresh button are in a row across the top, each limit has its own row, and the agent rings on the left line up with the limit rings beside them.
- The chat box now lights up while you hold a file, folder or picture over it, so you can see it will take the drop.

## [26.11.38] - 2026-11-10

### Added

- Pressing Escape now leaves the chat box, a text field or a button, so nothing keeps the focus; press Tab to go back to the chat box. Escape still closes an open menu, search or dialog first, and in the terminal it still goes to the shell.

## [26.11.37] - 2026-11-10

### Added

- In a chat, double-click a word in a message to select it, triple-click to select the whole paragraph, and right-click to copy what is selected. Text boxes, such as the chat box and search, now have a right-click menu to cut, copy, paste and select all.

### Fixed

- Pressing Tab when nothing in particular is selected, such as after closing Settings or search, moves the cursor into the chat box again, as the Jump to the composer shortcut says. Before, it stepped through the sidebar first.

## [26.11.36] - 2026-11-10

### Added

- A reply that was cut off because Patchwork quit, restarted for an update, or crashed now carries on by itself the next time Patchwork opens, in the same agent session and with its goal. A reply cut off twice, or one that ended with an error, has a Resume button instead.
- Settings → General has a new choice for replies that were interrupted when Patchwork closed: resume them at launch always, ask first, or never. With Ask, a card in the top right says how many were interrupted and resumes them when you click Resume.
- A reply that stopped because you ran out of usage can now wait for the limit: choose Resume when the limit resets under it, and it carries on by itself at that time, even if you restart Patchwork in between.

### Changed

- A running subagent is now listed once, in the lineage card, and no longer also in the list of background tasks under the reply. With the card closed, it is listed under the reply as before.
- Restarting to install an update no longer warns that tasks are running, because their replies now carry on after the restart. The warning still shows when Settings is set to never resume them.
- Opening Patchwork while it is already running now brings up the window you have instead of opening a second copy.

### Fixed

- Subagents that keep working after a reply ends now stay under Running agents in the lineage card until they finish. Before, they moved to Previous agents and showed as done the moment the reply ended.

## [26.11.35] - 2026-11-10

### Fixed

- The usage popup now shows the weekly Fable ring while Claude Code is working. Before, it only showed the session and weekly rings then, and Refresh did not bring it back.
- Opening or closing the model, effort, compact, access or agent menu under the chat box no longer moves the cursor into the chat box. It stays where it was.
- Closing the search bar in a chat no longer moves the cursor into the chat box. It goes back to where it was before you opened the search.
- Dropping a file on the chat box now closes the usage popup and puts the cursor in the chat box.

## [26.11.34] - 2026-11-10

### Added

- The usage popup now shows a ring for Claude Code's weekly Fable limit, with how much is used and when it resets, next to the session and weekly rings.
- You can now select text in a chat by dragging over it, across messages and code blocks, and copy it with Ctrl+C.
- Pictures and files can be pasted into the chat box with Ctrl+V or dragged onto it, and they are attached to your message. A copied picture is saved as a file first, so the agent can open it.
- Double-clicking in a text box selects the word under the pointer, and a triple-click selects the whole line.

### Changed

- When a project's folder is missing, Patchwork keeps looking for it, so plugging in the drive it lives on clears the warning without picking the folder again.

### Fixed

- Clicking anywhere in the composer now puts the cursor in it: the padding, the empty space under your text, or between the controls. Before, only a click on the text line itself worked.
- A message Patchwork could not send, such as one sent while a reply was still starting, now goes back into the chat box with the reason shown, instead of disappearing.
- Restoring a checkpoint puts its message back in the chat box even when you have already started typing there, ahead of what you wrote. Before, the message was lost.
- Your messages keep their spacing in the chat, so indented code and lined-up tables look as you wrote them.
- Committing, writing a commit message, or asking an agent to fix conflicts or pull request feedback in Source Control no longer lands in another project when you switch projects while it runs.
- Removing a project or deleting many archived tasks no longer freezes the window, and a project that cannot be removed now says why.
- A token pasted into a secret request no longer keeps the line break copied with it.
- Messages waiting to be sent are no longer lost when you stop a reply that was taking several of them at once, or when a goal ends with messages still unanswered.
- Agents' background commands no longer keep their output in memory after it has been read, so long sessions use less memory.
- Tasks that run every few hours now keep their interval across a clock change, and a daily task saved during the hour the clocks repeat no longer runs straight away.
- Very large replies no longer leave their changed files loading forever, and tools that print unusual characters no longer stop answering.
- The file menu that opens on @ no longer lists another project's files after you switch projects.

### Security

- Permission rules now read a command the way the shell runs it, so an allowed command can no longer hide a refused one behind a comment, brackets, or a wrapper such as env or xargs. An allowed command run from a path in the project, or with settings in front of it, now asks first.
- Commands that are allowed because they only read, such as search and git diff, now ask first when they are told to run another program or write a file.
- A link inside a project that points outside it is now treated as outside the project, so the agent asks before reading or changing what it leads to.
- Codex and Antigravity no longer start a reply without your permission rules when Patchwork cannot set them up; you see why instead.
- Updates are only installed when the release's description is signed with Patchwork's release key, so an older version cannot be offered as a newer one.
- Patchwork's database engine, its ZIP reader and its secure connection checks are updated to versions that fix known security problems, including trust in the distrusted emSign certificates.

## [26.11.33] - 2026-11-09

### Added

- Patchwork installs new versions on its own again. It checks for one shortly after it starts and then as often as Settings → Updates says, installs it in the background, and shows a card in the top right with a Restart button. A copy that cannot replace itself shows a Download button instead.

### Fixed

- Sending a message no longer opens extra Patchwork windows, and commands no longer hang waiting for a permission check that never answered. Each tool call an agent made had started another copy of Patchwork.

## [26.11.32] - 2026-11-09

### Added

- When Claude Code, Codex, OpenCode or Antigravity is not installed, setup's agent step and Settings → Providers now have a Download button that installs it with its maker's official installer, on Windows, macOS and Linux. A spinner shows while it installs, and if the install fails the reason appears under that agent. On Windows the agent is also added to your PATH, so typing its name in a new terminal runs it.

### Changed

- Patchwork now runs as a native app instead of inside a web page, so resizing the window and scrolling long chats stay smooth. Mermaid diagrams and HTML previews in replies aren't shown for now. It keeps using the settings and chats you already have.
- Patchwork no longer installs its own updates. Settings → Updates says when a new version is out and opens its download page. On Windows, Patchwork is now one program you download and run, with nothing to install.
- The model picker in the chat box and the command palette no longer has a Use a local model entry; local models are listed with the other models instead. Code in the side panel and in chat replies is coloured for more languages, and long files no longer pause the window while they open.

### Fixed

- Switching between chats no longer makes the conversation jump after it opens. It now appears at its final place right away instead of shifting as its file changes and restore buttons load.

## [26.11.31] - 2026-11-08

### Added

- In the archive, Shift+click selects every chat and task from the last row you clicked down to the one you shift-clicked, the same as in the task list, so a run of them can be deleted together.

### Changed

- Deleting archived chats or tasks for good now asks in a dialog that names what will go, such as "Delete 2 chats?", and Enter keeps them. Right-clicking a selected row in the archive deletes every selected chat or task, the same as the Delete key does.

## [26.11.30] - 2026-11-08

### Added

- The window title now shows the open thread's title, as Patchwork - <title>.
- The Changes view in the sidebar is now Source Control: commit with your own or a written message, push, open a pull request, and browse the branch's history in a graph that marks unpushed commits and the agent that made each one. When a pull request has failed checks or comments, Send to agent passes them to the task that wrote the code, merge conflicts get a Resolve with agent button, and a reply's changes can be undone from the commit they went into.
- A project's right-click menu in the sidebar, and the command palette, can now start a new task in a git worktree: a separate copy of the project on its own branch, listed as a project of its own, so the task's edits stay apart from your other tasks. Removing that project removes the copy, and Patchwork refuses while it has changes that aren't committed; the branch and its commits stay.
- A file's Diff tab now has Stage, Unstage and Discard buttons on each change, so you can keep part of a file's edits and undo the rest, and arrows that jump to the previous or next change. Select lines, or press a change's Note button, to leave a note under them; Send review then passes all your notes, with the lines they are about, to the task as one message.

### Changed

- The selected tab above a file (Plan, Code or Diff) is now gray with white text instead of blue, and its count stays readable on it, which looks better on the OLED theme.

### Fixed

- The Codex and OpenCode logos now show on the dark and OLED themes, where they were black on a dark background.
- The usage rings in the usage popover now show their full circle on the OLED theme, where the empty part was invisible.
- A new window now opens in your theme right away, instead of flashing the default theme until settings load.

## [26.11.29] - 2026-11-08

### Added

- Settings → General has an OLED theme, the dark theme with true-black backgrounds for OLED screens.
- Adding a project now opens a dialog inside Patchwork where you pick the machine, browse its folders, or type a path, instead of the system's folder picker. Machines from your SSH config are listed too, though only this computer can be opened for now.
- Settings → SSH lists the hosts in your SSH config with their user and port, tests whether each one lets Patchwork in with a key, and opens the config to edit it.
- Settings → Providers has a Local providers section with a tile for each model server on this computer, showing whether it is answering, which models it serves, and how fast, alongside servers running here that aren't added yet. A server that stops answering offers Find server, to look for where it moved, and Change address. LM Studio shows its own logo, and other servers on this computer show a plug.
- Adding a provider in Settings → Providers is now a grid of tiles with logos, with presets for OpenAI, Gemini, Grok, Mistral, Z.ai, Meta, Kimi, Qwen, MiniMax, Groq, Together AI, Fireworks AI, Cerebras, OpenRouter, and Perplexity beside DeepSeek, and Add a server for any other address.
- Settings → AI Tokenomics can pick the model that writes chat and task titles, so a local model can name every chat. With Only local models write titles on, a chat's first message is never sent to a cloud service for its title, and a chat without a local model keeps its first line as its title.
- The token counts above the chat box now show how long the latest reply took to start and how many tokens a second it wrote, for chats on API and local models.
- A reply from a local model that keeps repeating the same text, or reasons at length without ever answering, is now stopped with a message saying why, so it no longer ties up your server until you notice. Send a message to carry on, or pick another model.
- Use a local model, in the model picker and the Ctrl+K menu, finds a model server on this computer, adds it, and picks one of its models for the chat. Above the chat box, a local model's chat now says when its server isn't answering, with Find server, when the server no longer serves the chat's model, with the models it serves now, and when the model can't read the images you attached. Settings → Providers shows which local servers' models read images.

### Changed

- A chat artifact that is just a video now shows as a player the size of the video, instead of a full-width white page with a small black box. A video that can't load says so instead of showing an empty player.
- Settings has a shorter list. Agents, Skills, and Hooks are now tabs under Extensions, Logs sits at the end of General, Imports at the end of Projects, and every model provider, cloud or local, is in Settings → Providers, now with a sparkle icon.
- Each installed CLI in Settings → Providers has a Details button beside System Prompt, which opens a page of its own with the CLI's version, path, models, and settings, and buttons for its MCP servers, plugins, and other listings. OpenCode and Antigravity have this page now too.
- The model picker marks each local model with this computer, beside its provider's name.

## [26.11.28] - 2026-11-07

### Added

- A video opened in the file viewer now plays on a Video tab, in place of the Code and Diff tabs, which could not show it.

## [26.11.27] - 2026-11-07

### Changed

- The version chip at the top of the window shows the version without a leading v, as 26.11.26 instead of v26.11.26.

## [26.11.26] - 2026-11-07

### Changed

- Installed agents now show their version without a leading v: "Ready · 26.11.24" instead of "Ready · v26.11.24", in Settings → Providers, the usage popup and onboarding.

### Fixed

- The eye button beside a provider's API key now shows the key you saved, in Settings → Providers. It used to leave the field empty.

## [26.11.25] - 2026-11-07

### Changed

- The goal banner above the chat box now shows tokens and time the same way as the rest of the app, for example "19.4k tokens" and "3m 05s" instead of "19k tokens" and "3m 5s".

## [26.11.24] - 2026-11-06

### Fixed

- Mentioning a file or folder whose name has spaces with @ now keeps the whole path. Its chip in a sent message and in a restored draft covers the full path, instead of stopping at the first space.

## [26.11.23] - 2026-11-06

### Fixed

- Queueing a message while a reply is working through its plan no longer hides the plan steps above the composer. They stay until the reply finishes, as they do without a queued message.

## [26.11.22] - 2026-11-06

### Added

- The vision model in Settings → Providers can now be a Claude Code or Codex model you're signed in to, not only an API provider's. Its empty choice now says "The chat's own model" instead of "Default", since that's where the images go.

## [26.11.21] - 2026-11-06

### Fixed

- A chat with the built-in API agent no longer fails every message with "Unterminated string…" (400) after the model's tool call is cut off at the output limit. Chats already stuck this way work again on their next message.

## [26.11.20] - 2026-11-06

### Fixed

- The window no longer shifts up and leaves an empty band at the bottom. When it did, the toolbar and the Tasks and Changes buttons were off the top of the window, so you couldn't switch the sidebar back from the Changes view.

## [26.11.19] - 2026-11-06

### Fixed

- Opening a chat sometimes showed messages from the chat you had open before, or the wrong place in it. Each chat now opens with its own messages, at its end.
- Searching in one chat and then opening another no longer carries the search over and scrolls the new chat to an unrelated match. Each chat now opens with an empty search, at its end.
- The arrow keys in the sidebar now move through Favorites and Chats as well as the projects. Before, they jumped from a favorite or chat to the first project and never went back up, and a task you favorited could not be reached from the keyboard.
- Unpinning or unfavoriting a task now puts it back where it was in its folder. After you had dragged other tasks into a new order, it used to land at the top instead.
- Closing the open chat with Ctrl+W, or archiving it from the sidebar, no longer flashes the empty new-chat screen while the next chat loads, where anything typed started a new chat.

## [26.11.18] - 2026-11-06

### Added

- A chat now has a rail of short marks along the right edge of the conversation, one for each message you sent, with the turns on screen lit. Hover it to preview a message and the start of its reply, and click a mark, or use the arrow keys and Enter, to jump to that turn.
- A search button now sits beside "Open in editor" at the top of a chat, and Ctrl+F (Cmd+F on a Mac) opens it too. It widens into a find field that counts the matches in the conversation, highlights them, and steps through them with Enter, Shift+Enter or its arrows, scrolling to each one; Esc closes it.

### Changed

- The "Open in editor" button at the top of a chat is now a rounded rectangle with the same background, border and soft shadow as the card below it, so it fits in with the rest of the conversation instead of floating as a tinted pill.
- The conversation's scrollbar is now a thin line, like the ones in the sidebar, so it sits quietly beside the new turn rail.

## [26.11.17] - 2026-11-05

### Added

- A chat in a project now has an "Open in editor" button floating in the top right corner of the conversation, which opens the project's folder in your code editor in one click.

### Changed

- An image opened in the file viewer now shows on an Image tab, in place of the Code and Diff tabs, which could not show a picture. It opens there even from Show changes, which used to land on an empty diff.

## [26.11.16] - 2026-11-05

### Added

- Pictures you pick as a chat background in Settings → General or in a chat's background picker now stay there as their own tiles, named after their file, with a button to delete one and an Undo right after; you can also drop a picture on the picker or paste one into it, large photos are shrunk so chats stay quick, and the same photo picked twice is kept once. The first tile goes back to the default background and shows as picked when nothing else is, the arrow keys move between the tiles, and a chat's background picker no longer darkens the chat, so each pick shows on it. A new Background strength row in Settings → General sets how much of the background shows through: Subtle, Medium or Strong.

### Fixed

- A file dropped on a dialog that covers the chat box, such as Settings, no longer also attaches to the chat behind it.
- A symbol in a reply that is meant to sit over a letter, such as a slashed circle written on its own, no longer overlaps the words beside it.

## [26.11.15] - 2026-11-05

### Removed

- Settings → Account is gone, along with signing in, license keys and the free trial, so Patchwork never asks for an account. Every chat can have its own background for everyone, and Patchwork is now free under the MIT License.

## [26.11.14] - 2026-11-05

### Changed

- Settings → Account no longer shows the license key field while a key is active. Remove the key to enter another; the field still shows when there is no key, or when it has expired or is paused.

### Fixed

- Settings → Account now appears all at once instead of growing as the account, license and devices load, and opens straight away the next time. Its buttons no longer dim for a moment while the device list loads.

## [26.11.13] - 2026-11-05

### Changed

- Patchwork now downloads its updates from its GitHub releases, and the release and license links in Settings → Updates point to the renamed Patchwork repository on GitHub.

## [26.11.12] - 2026-11-05

### Changed

- Account now sits right below General in the Settings sidebar, so signing in and your license are easier to find.

## [26.11.11] - 2026-11-05

### Added

- You can now create a Patchwork account and sign in from Settings → Account, with a code sent to your email, and see or sign out the devices you are signed in on. Your license now lives there too, and a key works only while you are signed in to the account it was bought for. A new account can try Basic free for 14 days with the Activate 14-day trial button.

## [26.11.10] - 2026-11-04

### Added

- Right-click a chat or task in the sidebar and choose "Add to favorites" to move it into a Favorites section at the top, which shows once you have a favorite. Tasks in a project can also be pinned from the same menu, which lists them first in their project above its folders, and they go back into their folder when unpinned. Favorites show a star and pinned tasks a pin beside their title.

### Changed

- The check beside a finished chat in the sidebar, and the check or cross at the end of each step the agent runs in a chat, are now plain, larger marks without a tinted circle or a bouncing pop. They are easier to read at a glance.

### Fixed

- The background picked in Settings → General now shows behind your chats. Before, no background appeared, neither the one for every chat nor a chat's own.

## [26.11.9] - 2026-11-04

### Added

- Chats can have a background, like a chat app's wallpaper. Pick one for every chat in Settings → General, from a few ready-made ones or your own picture. On the Basic plan, right-click a chat in the sidebar and choose Background… to give it one of its own, and enter your license key in Settings → License.

## [26.11.8] - 2026-11-04

### Changed

- Each step in a reply now shows a spinner while it runs and a check or a red cross when it ends, beside the lines an edit added and removed or how many tests passed and failed. "Working for" shimmers while the agent works, and scrolling a step's output no longer scrolls the chat behind it.
- The chat box and your messages have rounder corners, rows in the sidebar are roomier with long titles fading out at the edge, and the selected task is tinted blue. A chat that finishes while you are in another one shows a check in the sidebar until you open it, and the status bar shows Done when the open chat's turn ends.

## [26.11.7] - 2026-11-04

### Changed

- A command Patchwork's own agent runs no longer gets killed when it runs out of time. It keeps running as a background job listed under the reply, where you can stop it, and the agent can read its output or stop it too. Stopping a command, a plugin's hook or a project check now asks it to end first, forces it 3 seconds later, and takes along everything it started.

### Fixed

- Codex now asks its questions in the question card in every chat, like the other providers, instead of listing the options as text in its reply. Before, it could only do this in plan mode.
- Codex now asks for passwords, tokens and keys in the private card in the chat, like the other providers, instead of asking you to type them into your reply.

## [26.11.5] - 2026-11-04

### Added

- An agent can now ask you for a password, token or key in a card in the chat instead of asking you to paste it into a message. What you enter never shows up in the conversation, and only the agent's commands can read it.

### Changed

- Settings has a shorter list. Appearance, Chats and Notifications are now one page, Settings → General, and each project in Settings → Projects has its own switch for running checks after every task. Claude Code's and Codex's flags and models share one page, Settings → CLIs, with a switch between them.
- Agents, plugins and checks now run their commands in bash, and find every tool your terminal finds, including those added in your shell's startup files for zsh, bash or fish. A command that runs out of time now stops along with anything it started.
- Terminals in the panel now keep running when the window reloads and come back with their screen as you left it. Closing a terminal ends everything it started, a terminal no window shows closes after two hours idle at its prompt, and anything left running after Patchwork was force-quit is ended at the next launch. You now pick the shell from the new-terminal button instead of Settings → Terminal.

### Fixed

- Commands Codex runs now show in the chat as the agent wrote them, without "/bin/zsh -lc" in front, so they read the same as in the approval card. Before, some commands looked like they ran in a different shell than others.

## [26.11.4] - 2026-11-03

### Fixed

- Commands an Antigravity agent runs now show in the chat with the command line and its output, where each one showed only an empty "$" before. A reply that ran several different commands is no longer stopped as if the agent were stuck repeating the same command.
- On a computer without Git, the changes list stays empty quietly instead of writing "Failed to run git: program not found" to the log each time the project changes.
- A chat whose title is taken from its first message, as when no Claude or Codex is installed to write one, no longer gets a title such as "{" when the message starts with pasted JSON or code. It uses the first line with a letter or digit instead.

## [26.11.3] - 2026-11-03

### Added

- Select text in a reply and press Quote, or R, to add it to the chat box as a quote. Commands such as /goal at the start of a message become chips like mentions do: the first Backspace or Delete selects a chip and the second removes it. Typing @ now lists folders too, and Tab opens one to pick a file inside; clicking a file in the chat box opens it in the file panel. Unsent messages are kept per chat when Patchwork is reloaded or restarted. Settings → Chat has a new switch, Enter steers a running reply, so Enter steers and Ctrl+Enter queues instead of the other way round. The model button shows only its icon when the chat box is narrow, and Enter with Alt or with two modifiers no longer sends.

### Changed

- The Projects step of setup is now two buttons, Open a folder and New project, with the projects you add listed below them. New project asks for a name, then Create in… picks where its folder goes. The Imports and Projects steps both have a Skip button, so you can move on while conversations are still being scanned, or without adding a project.
- The setup screen now shows the Patchwork logo, the three-coloured cube, at its top left instead of a plain "P" square.
- Setup now ends with a Ready step instead of Devices: it lists your agents, how many conversations were imported and into how many new projects, and your active project, with where tasks run below, and its button is Start your first task. On the Agent step you can pick the default agent from tiles under the list, also when only one agent is connected. Imports show which provider is being imported and how far along it is, and Continue shows a spinner while it saves. Moving between steps slides the new step in from the side you came from, the timeline fills with the logo's colours, and the current step has a small animated ring. The Projects step's two buttons are now large plain tiles. Picked choices have a plain grey highlight. Screen readers hear each new step's heading and which steps are done.

### Fixed

- An agent that edits several parts of one file in a single step, such as eight edits sent together, is no longer stopped as if it were stuck repeating itself. Each of those edits now counts as progress, as edits made one after another already did.

## [26.11.2] - 2026-11-03

### Added

- Each chat now keeps its own log, and a chat's right-click menu in the sidebar has Open logs, which opens a report of what Patchwork runs on, the chat's settings, how each reply went and the chat's log, with secrets and your name left out, ready to send when something goes wrong. Settings → Logging lists the chat logs and has a switch to hide Open logs from the menu.

### Changed

- The images and other files a reply made now sit in a neat list above the changed files, one row each with a small preview, its type and its size, instead of cards of different sizes scattered across the chat. It shows the first three, and the rest are a click away in the changes view.
- The Agent chip in the chat box, and the Agents entry in Settings, show the robot again instead of an identity card.
- Each launch's log folder now holds only files, with no folders inside, so it zips up and sends as it is, and a chat's own log and the report its Open logs writes sit side by side. Settings → Chats and threads is now Settings → Chats, and a chat or task that no longer exists is reported as "Chat not found" everywhere.
- Chats with API providers such as OpenRouter, DeepSeek, OpenAI and Kimi now reuse the part of the conversation the provider has already seen, so long chats cost less and answer sooner. The token counts under a reply now include what was read from the cache and written to it.

### Fixed

- A Claude reply that fails while a command it started keeps running in the background, such as a dev server, now ends right away with its error instead of looking like it is still working until the command stops. Your next message gets an answer as usual, and the command's result still shows when it ends.
- In the chat box's agent menu, each agent's description now stays cut off at the same spot. Moving the mouse over the menu no longer shifts where the dots fall.
- Copying text from a chat and pasting it into a terminal or another app now gives just the words you see, without the backticks, asterisks and other formatting marks it used to carry. Pasting it into the chat box still keeps its code, bold text, lists and tables.
- The Checks card under a reply now names the test that failed, and why, for projects tested with Node 22's built-in test runner. Before, it listed stray lines from the test output instead, and a run that found no tests counted as a pass.
- The files a reply changed, and the pictures and file cards in the chat, no longer blink out and back each time the reply updates while it is still working. They stay in place until the new list is ready.
- Sending, queueing and stopping in a chat are more dependable: a new chat shows as working until its first reply begins, a queued message is no longer lost when a reply ends at the same moment, and Stop no longer freezes when an agent stops responding or is pressed before a reply starts. A scheduled task that cannot start no longer leaves an empty chat in the sidebar, a terminal you close always ends, and failed saves in Settings now go back to what was there and say so.
- A chat whose reply has finished but left subagents or other background tasks running now shows as working: the status bar no longer says Idle, the sidebar shows its spinner, and the reply's top line reads "Waiting for 3 subagents" with the moving highlight until they finish.
- Check again on the setup screen now finds an agent you installed after opening Patchwork. Before, it kept showing the agent as not installed until Patchwork restarted.
- On Windows, Patchwork now finds an agent or tool whose install folder uses a setting the installer created while Patchwork was open, such as the folders nvm for Windows adds. Before, it was only found after restarting Patchwork.
- A reply that edits the same file several times in a row is no longer stopped with "the agent called Edit 8 times in a row without getting anywhere". Each change to a file now counts as progress, so only calls that really repeat with the same result stop the reply.
- The task list above the chat box now folds away a moment after a reply ends, also when the reply stopped or failed partway. Before, a list left half done stayed on screen with its progress bar until you sent another message, so the chat looked busy when nothing was running.

## [26.11.1] - 2026-11-02

### Added

- The Agent picker in the composer now shows each agent's description under its name, the same text the & menu shows. Long descriptions stop after two lines.
- A reply can now show whether your project's own tests still pass. Turn it on for every project or one at a time in Settings → Checks, and the project's check or test command runs after each task that changed files, with a Checks card under the reply showing what passed or failed and a way to run it again.

### Changed

- On Linux, choosing a file or folder (adding a project, Change folder, exporting a chat, and the like) now opens your desktop's own file dialog, such as KDE's on Plasma, instead of a GTK one.
- Agents that run through an API key, such as DeepSeek, now carry on when a reply is cut off at the model's output limit instead of stopping mid-sentence, and try longer before giving up on a busy server. They also no longer write over a file you changed while they were working, edit files with Windows line endings, and read several files at once.
- When Claude Code is signed out, or too old for the model you picked, the error in the chat now says how to fix it: sign in again from a terminal, or update Claude Code.

### Fixed

- After Change folder on a project, the branch, the Changes list and the files @ offers now switch to the new folder right away, and edits there show up as they happen. Before, they kept showing the old folder for a while.
- Opening Patchwork from inside a Claude Code session no longer makes its Claude agents and terminals act as part of that session, or refuse to start as a nested one. Your own sign-in and provider choices still carry over.
- A question an agent asked still works after Patchwork restarted or the reply was stopped: your answer is sent to the agent as your next message, instead of nothing happening.
- When two chats work in the same project at once, a file neither of them named is no longer listed under both replies' changes, which made one reply's pictures show up in the other's.
- Switching between chats no longer briefly shows the previous reply's files and thumbnails under a reply whose own are still loading.

## [26.11.0] - 2026-11-02

### Added

- When a release turns out to be broken and is withdrawn, Patchwork now goes back to the previous version at its next update check, the same way it installs an update.

### Fixed

- While a chat is compacting its context, the send button now waits until compacting ends, and you can keep typing in the meantime. If a queued message you are editing gets sent first, what you typed stays in the message box as a draft instead of being lost.

## [26.3.9] - 2026-11-01

### Changed

- You can now switch off every agent and API provider in Settings → Providers, including the last one, instead of the last switch staying locked. A new chat started with nothing switched on can't be sent and says "No agents connected. Turn one on in Settings → Providers." instead of quietly using Claude Code.

### Fixed

- Clicking Usage at the bottom of the sidebar no longer turns the whole window blank when no agent with plan limits is switched on, such as when you use only API providers. The Usage popover now lists only the agents switched on in Settings → Providers, and says "Unable to get usage stats" when the ones you use have none to show.
- Errors in the Window log now say what went wrong, not only where it happened.

## [26.3.7] - 2026-11-01

### Fixed

- The agent menu in the chat box no longer runs off the top of the window when a project has many agents. It shows about a dozen at a time and scrolls the rest.

## [26.3.6] - 2026-11-01

### Added

- The agent button in the chat box's toolbar lists the agents a chat can summon, including the project's own. Pick one to make it this chat's agent, or pick No agent to remove it. Each agent's pencil opens its file in your editor.

## [26.3.5] - 2026-11-01

### Changed

- The task list above the message box shows its progress as one bar that fills as tasks finish, instead of a strip of dots that slid along with the current task.

### Fixed

- Stopping a reply keeps your queued messages queued instead of marking them as sent. A message the agent never answered comes back as queued, and a message sent just as a reply starts is refused with a notice while your draft comes back.
- If a message fails to send, your draft and attachments come back in that chat, where the error shows. Resuming a queued message keeps its pictures and dropped files, and restoring a checkpoint keeps a draft you have started writing.
- Switching projects opens a chat from the project you picked, and a new chat is no longer replaced when an older chat finishes loading.
- Tab and Space work on the buttons, links, and menu items that have focus. They no longer move focus to the message box or toggle the sidebar while one of those has focus.
- An attached picture that can no longer be shown, because its file is gone or its preview fails, shows its file icon instead, and is tried again the next time it appears.
- Closing a terminal now fully ends its shell, instead of leaving it behind as a finished process.
- A key press the agent makes with an unknown key name no longer leaves Shift, Control, or Alt stuck down.
- A scheduled task whose time falls in the hour the clocks jump forward now runs an hour late, instead of switching the schedule off. A chat started by a scheduled task shows the task's name in the sidebar right away.
- A plugin hook that never reads its input now stops at its timeout, instead of holding the agent's tool call past it.
- Servers from an older MCP settings file are moved over even when an earlier move was cut short or a server name is unusual.

## [26.3.4] - 2026-11-01

### Added

- Screen readers and desktop automation tools can now read and use every part of the app: every button and field has a name, menus, tabs and dialogs say whether they are open or selected, errors are announced, and the sidebar, file panel and terminal panel resize with the arrow keys. Buttons that appear on hover, file mentions in your messages, terminal tabs and subagent details can all be reached with the keyboard, and the loading indicators in onboarding, API provider settings and the usage popup now use the steady spinner.

### Changed

- Agents connected through an API provider hold up better on long tasks: condensing a long conversation keeps the most recent exchanges word for word, very long command output is saved to a file the agent can read back instead of filling the conversation, a request that fails for a moment is tried again, and an agent that keeps repeating the same call is told to stop. Sending /compact while a reply is running now condenses the conversation without ending the reply.

### Fixed

- The Tasks bar above the chat box now highlights the task the agent is working on, and its dots slide along so that task is always in view, with a count of the tasks before and after it. Before, it could highlight an earlier task, light up two tasks at once, or name the wrong task once a reply stopped.

## [26.3.2] - 2026-10-31

### Fixed

- A long reply no longer stops early when the agent condenses its conversation. The agent keeps its open task list through the condense, so it finishes those tasks instead of stopping with them unfinished.

## [26.3.1] - 2026-10-31

### Removed

- A reply no longer stops with "The agent ran longer than 4 hours and was stopped." The agent now works until it finishes or you stop it.

## [26.3.0] - 2026-10-31

### Fixed

- With a vision model set in Settings → API Providers, the model you chose for the task now does the work when you send an image. The vision model first describes the image, copying any text in it, and the task's model answers from that description; before, the whole reply went to the vision model and the task's model never saw the image.

## [26.2.9] - 2026-10-31

### Changed

- Once every step in the task list above the chat box is done, the list shows it complete for a moment and then folds away; a new list brings it back. Background tasks now sit above the task list instead of below it.

### Fixed

- The task list above the chat box now follows the agent's progress step by step. Claude Code agents on newer models keep it with the task tools they actually have, instead of looking for one they lack, and every agent is told to mark each step in progress and done as it goes.
- Pasting a message of short lines, file paths, names or Markdown lists into the chat box keeps it as text with its line breaks, instead of turning it into a code block. Words quoted in backticks paste as inline code.
- The model menu no longer fails with "GitHub answered 404 Not Found". Claude Code, Codex and Antigravity models now come straight from each agent's installed CLI, so the list matches what that agent can run, with Claude Code's older models still under their own heading.
- Chats with API providers now compact their context when it fills up, also after you change the compact window while the agent is replying, and compacting a long chat takes seconds instead of minutes. While it runs, the line at the top of the reply says "Compacting context" with the same shimmer as "Working for"; afterwards a "Context compacted" line marks the spot, and clicking it shows the summary the agent carried on from.

## [26.2.8] - 2026-10-30

### Fixed

- The Usage popover at the bottom of the sidebar now lists OpenCode when it is switched on in Settings. Before, OpenCode never appeared there. Its panel says OpenCode has no plan limits to show.

## [26.2.7] - 2026-10-30

### Changed

- A reply's reasoning shows again as "Thinking" and "Thought" rows beside its tool calls; click one to read the full reasoning. The line at the top of a reply now says "Working for 12s" while the agent works and "Worked for 12s" when it is done, instead of "Thinking for" and "Thought for".
- An HTML or SVG artifact that draws nothing — a bare broken image, or a script that failed before it changed the page — now shows "This artifact rendered nothing visible." in a tidy box instead of an empty frame with a broken-image icon.
- Each of Patchwork's own MCP servers is now kept in its own file, named after the server, in an MCP folder inside Patchwork's config folder, instead of all in one shared file. Your servers move over on the next start, and Settings → MCP opens each server's own file.
- The system prompt you give an API provider in Settings → Providers now comes after the project's own instructions file, so a project can no longer override it, as with the other agents.
- While an agent works, its reply now shows "Thinking for 12s" with a grey shimmer that becomes "Thought for 12s" when done, and the separate reasoning rows are gone. Text now appears word by word even when it arrives together with a tool call, and the chat no longer jumps as a reply starts, grows or ends. The plan above the chat box now opens collapsed and keeps naming the step a stopped reply was on.

### Fixed

- The system prompt you set for Antigravity in Settings → Providers now reaches it at the start of each new chat. Before, Antigravity never saw it, and a plugin hook that runs when a chat starts could stop Patchwork's permission rules from applying to Antigravity.
- Permission rules for editing files now also apply when Antigravity writes a file. Before, its file writes slipped past those rules.
- A change to Claude's system prompt in Settings → Providers now applies to chats you already started, from their next message. Before, a chat kept the prompt it began with.
- In the changed files card under a reply, each file's added and removed line counts now line up in columns against the right edge, and a note such as "No changes" sits at that same edge.
- The icons on the steps in a reply now line up with the words of the line above them, instead of sitting indented to the right.
- Claude's reply now streams in word by word after a long think, instead of appearing all at once when the thinking ends.

### Removed

- Long agent turns on API providers no longer stop with "Stopped after 400 model requests in one turn". A turn now runs until the agent finishes or you stop it.

## [26.2.0] - 2026-10-30

### Changed

- A step that is still running in a reply, such as Thinking, now shows a smooth grey shimmer across its label instead of a spinner beside it.

### Fixed

- A new chat now appears in the sidebar the moment you add it, instead of after a pause of a second or two, and the compaction ring in the chat box no longer turns into an arrows icon for a moment when you add a chat.
- Holding Ctrl+W in the sidebar now archives chat after chat until the list is empty, instead of stopping partway and moving the cursor into the chat box.
- Long chats you have already opened now open as quickly as short ones, and their file cards and images show at once instead of popping in.
- The progress chips in the Tasks box above the chat box now always sit at its right edge, also before the agent has started a step.

## [26.1.9] - 2026-10-30

### Changed

- In Settings → Providers, the Vision model picker now sits under the API providers, and Default for new tasks is a plain dropdown. Model pickers in Settings call their empty choice Default, and dropdowns there no longer darken or flash blue when clicked. The Computer use switch now decides whether the agent may use the screen without asking, and Permissions lists only Run commands for now.

## [26.1.8] - 2026-10-30

### Changed

- In Settings → Providers, the Prompt button is now System Prompt, for agent CLIs and API providers alike. Its editor has a Clear button that empties the text, so you can remove a system prompt; nothing changes until you press Save.

## [26.1.7] - 2026-10-30

### Changed

- Settings → Providers: each API provider, such as DeepSeek, now has a Prompt button next to Edit, like the agent CLIs, instead of its system prompt sitting in the Edit form. Prompt opens the field under the provider with Save and Cancel under it, and clicking away no longer saves.
- In the Usage popover, "Up to date" now swaps back to the plan badge at once when it is done, instead of fading out slowly.

## [26.1.6] - 2026-10-29

### Fixed

- Refreshing Antigravity in the Usage popover now briefly shows "Up to date" when there is nothing new, like Claude Code and Codex. Before, it showed nothing at all.
- The spinners in a running reply now sit level with their text instead of a little too high. The one beside "Working for" is now the same size as the others, sits just as close to its text, and lines up with the step icons below it.

## [26.1.5] - 2026-10-29

### Changed

- The Usage popover at the bottom of the sidebar now always shows Claude Code, Codex and Antigravity when they are installed, so Antigravity no longer disappears, and it no longer lists API providers, which have no plan limits. Its refresh button refreshes only the provider you are looking at, and briefly shows "Up to date" when there is nothing new. When Anthropic is rate-limiting usage checks, Claude Code's panel shows a red "Rate limited" with the minutes left until it checks again.

### Fixed

- The Tasks list above the chat box now fills in for Claude Code, Codex and OpenCode as they plan and work through a task, not only for API providers such as DeepSeek. Their task updates no longer show up as separate steps in the reply, since the list already shows them.
- While a reply is running, the spinner and text of the "Working for" line now line up with the steps below it, such as "Thinking". They used to sit a little to the left.

## [26.1.4] - 2026-10-29

### Fixed

- The compact button under the chat box now shows how full the context is when it is set to When full. Its ring used to stay empty there, and now it fills against how much the chat's model holds, for Claude Code and Codex models. When Patchwork can't tell how much the model holds, the button shows a compress icon instead of an empty ring.

### Removed

- The compact button under the chat box and Settings → Tokens no longer offer 1M and 2M. A chat already set to one of them keeps it.

## [26.1.3] - 2026-10-29

### Added

- Settings → Providers can now give each provider its own system prompt: a Prompt button on the rows for Claude Code, Codex, OpenCode and Antigravity, and a System prompt field in each API provider's form, such as DeepSeek's. A provider's prompt is sent when a task on it starts, after Patchwork's own instructions. Every prompt is blank until you write one.

### Changed

- A plugin that only runs hooks now needs just one file in its folder, holding its hooks, and is named after the folder. The separate manifest file is no longer needed, and Settings → Hooks says so when there are no plugins yet.

### Fixed

- A failed command that runs several programs in a row is now labelled "Failed command" in the chat. Before, it was named after its first program, so a failure in a later part read as, for example, "Failed git" even when git had worked.
- In the Changes list, every file's added and removed line counts now sit right next to its diff button. Before, files with few removed lines left a gap there, so some counts looked far from the button.
- Agents are now told the shell their commands really run in. Claude Code only runs bash or zsh and Codex always uses your login shell, so picking another shell in Settings used to tell them the wrong one. When your shell is fish, plugin hooks and API provider agents now run their commands in bash, which they are written for, and agents on zsh are warned about the quoting zsh needs.

## [26.1.2] - 2026-10-29

### Changed

- Patchwork's config folder now holds only what you edit: your skills, agents, plugins, MCP servers and API providers. Chat history goes to the system's data folder, and files Patchwork rebuilds on its own go to the cache folder. Logs go to the system's log folder. Your existing files move there by themselves the first time this version opens, and leftovers from older versions are removed. A plugin's hooks can now be written inside the plugin's own manifest instead of a separate file.
- The spinner beside "Working for…" above a reply now starts at the left edge of the line, where the finished "Worked for…" text starts. Before, it sat indented.
- The button in the chat box that sets how hard the agent thinks is now named Effort when you point at it, instead of Thinking.

## [26.1.1] - 2026-10-29

### Added

- The chat box has a new size next to Thinking that sets when the chat's context is summarized, from 128k up to 2m or only when full, shows how full it is, and can compact it now; each agent's default is in Settings → AI Tokenomics. API providers, Codex, OpenCode and Antigravity now compact on their own as well, and a local model, such as one in LM Studio, compacts before its loaded context fills up instead of losing the middle of the chat. While a chat compacts, its divider reads Compacting context and then Context compacted once it is done.

### Changed

- Patchwork is now free software under the GNU Affero General Public License, version 3 or later. Settings → Updates shows the license and links to it, and a commercial license is available for anyone the AGPL does not suit.
- Settings → Hooks now shows each entry on its own row that says in plain words when it runs and what it does, such as "Before shell commands" and "Refuses waits with no time limit", instead of raw event names and patterns. Click a row to see its full command and timeout, and a row now says which agents skip it, such as OpenCode.

### Fixed

- A reply no longer bounces up and down while it streams in. New lines now appear where they belong and the chat moves only as much as the words that arrive, and if you scroll up during a reply it stays where you put it.
- When an agent leaves a command running after its reply, such as a dev server, the chat box now shows Stop to end it. Before, only Send was there, so the chat looked stuck until the command ended on its own.

## [26.1.0] - 2026-10-29

### Changed

- Behind-the-scenes improvements, with nothing new to see.

## [0.11.3] - 2026-10-29

### Fixed

- Permission rules now apply as you change them. A rule you add, switch off, or edit decides an agent's next call straight away in every access mode, and a request already waiting is answered by the rule you just saved. Until now a running agent kept the rules it started with, and in full access a refusal could be missed altogether.
- A message you send while an agent is still working now leaves one working reply, not two: the reply your message interrupted is marked finished as the agent turns to what you said.

## [0.11.0] - 2026-10-28

### Changed

- When a lot of a reply arrives at once it now appears in one go instead of fading in word by word, so a fast answer no longer trails behind. A screen reader reads the reply as whole text, not one fading word at a time.
- A reply's status line now stays at the top of it, saying what is happening while it works and what it took once it is done, and it says how many steps were folded away. Icons beside running work stay still, details grow open instead of appearing, and a finished thought says how long it took instead of showing a line of its own text.

### Fixed

- Claude now finds your skills on Windows too, where they used to be missing. Every agent is also given exactly the skills you have switched on, so a skill you turn off stops being offered straight away.

## [0.10.40] - 2026-10-28

### Added

- Settings → Providers now has a Download button for Claude Code, Codex and the OpenCode CLI, like the one the Antigravity CLI had. Each runs the agent's official installer and puts it where that installer normally does, and the Antigravity CLI now installs there too instead of in a folder of Patchwork's own. On Windows, only the Antigravity CLI can be downloaded this way for now.

### Changed

- The folders Patchwork builds from your agents and your enabled skills, in its config folder, now have names that say what they hold and sit next to the folders they come from.
- A reply now appears a word at a time at a steady pace while it streams, with each new word fading in, instead of jumping forward in chunks, and each new step in a reply settles into place rather than popping in. Turning on reduced motion in your system settings switches this off.

### Fixed

- A background task Claude started, such as a command it left running, no longer stays listed as running in the chat after it has finished when Claude's report of its end goes missing.

## [0.10.39] - 2026-10-28

### Fixed

- On Windows, chats and agents no longer open a stream of command prompt windows, Open in editor finds VS Code, VS Code Insiders, and Cursor, and the model picker lists every model instead of only Default. Settings → Providers notices an agent CLI installed or removed while Patchwork is open, Settings → Environment offers Git Bash, PowerShell, and cmd for the commands agents run, and Stop ends an agent along with everything it started. Permission rules now apply to Codex and Antigravity on Windows, and the Antigravity CLI can be downloaded from Settings → Providers there too.

## [0.10.38] - 2026-10-28

### Added

- Codex chats can now be compacted from the chat box, as Claude and OpenCode chats already could, to free up context in a long conversation.
- Every finished reply has a Fork button that opens a new chat with the conversation up to that reply, so you can try a different direction without losing the original chat.
- Settings → Claude CLI now lists the feature flags and models the installed Claude Code is using, like the Codex CLI page, and the thinking picker in the chat box now offers only the levels the model you picked accepts.
- A project's right-click menu in the sidebar has "Open folder", which shows the project's folder in the file manager.
- Background work the agent starts and leaves running, such as a command, a subagent, or a workflow, now appears above the chat box with how long it has run, until it finishes. You can stop it there when the agent allows it; Codex commands show without a stop button. Claude waits for its background work to report back, so it can carry on with the result.
- Formulas in chat replies now render. Wrap one in double dollar signs, inline or on a line of its own, and copying it gives back the formula as typed. Single dollar signs stay plain text, so prices and shell variables are not read as formulas. Code in chat and the Canvas is coloured more accurately, and added and removed lines in a diff show in green and red.

### Changed

- Stop now interrupts a Claude or Codex reply instead of shutting the agent down, so Claude answers your next message straight away in the same session instead of starting up again.
- Settings → Agents now has one Providers page instead of separate CLI Providers and API Providers pages. Installed agents and your API providers are listed together, and an API provider's form opens on the same page.
- Settings → Scheduled shows each task as a card with its schedule, its project or scratch chat, its agent, its recent runs, and when it runs next. Paused tasks are marked Paused. New task and Refresh sit in one row at the top, and the task form labels every field.

### Fixed

- A chat or task that starts with an attached file or a file mention is now titled from the message after it, not from the file's name. A message that is only files gets no title.
- On Wayland, a file, folder, link, or editor that Patchwork opens now comes to the front instead of staying behind your other windows. Showing a file in the file manager does too.
- Fetch models in Settings → Providers now explains why a provider returned no models, instead of showing an empty list. Local servers such as LM Studio need /v1 at the end of the Base URL, and the message says so.

## [0.10.37] - 2026-10-28

### Added

- When an agent makes an image, such as a logo or a screenshot, its reply now shows a thumbnail you can click to open in the side panel. Other files it makes, such as a PDF, show as a card with their type and size and a button that opens the file in its usual app. Text files still appear only in the reply's list of changed files.
- A plugin in Settings → Hooks can now run commands in your project when you send a message and when a reply finishes or is stopped. Each plugin can be switched on or off there, and a hook that fails never stops the reply.
- With computer use on in Settings → Permissions, the panel under the chat has a Screen tab that shows the screen as the agent sees it. Capture takes a new picture, and Live keeps taking new ones. It only shows the screen: every click and keystroke still goes through the agent with your approval.
- Each task in Settings → Scheduled now shows its last few runs as dots under its schedule, with the newest one spelled out. Hover over them to see when each run happened, failed, or was skipped, and why.
- Mermaid diagrams in a reply are now drawn as diagrams instead of shown as code, whichever agent wrote the reply. HTML and SVG artifacts are shown running too, in a frame that cannot reach the rest of Patchwork. A button on each one switches between it and its source, and another copies the source.
- Settings has a new Scheduled page where you give a prompt a name and a time, such as every few hours, every day, on weekdays or on the days you pick, and Patchwork starts it on its own in the project you choose or as a chat. You can switch a task off, start it now with Run, edit or delete it, and see when each task last ran and when it runs next. Tasks only run while Patchwork is open.
- Settings has a new Plugins page that lists each plugin bundle with the skills and tools it adds. Patchwork comes with one bundle that has two starter skills, one for reviewing a change and one for writing a scheduled report. Bundles made for Codex work as they are.
- Settings has a new Codex CLI page that shows the version of Codex you have installed, its feature switches and its models. From there you can also run Codex's own health check and list its servers and add-ons.
- Settings → Permissions has a new Computer use switch. When it is on, Patchwork's own agent can take screenshots and move the pointer, click, type, press keys and scroll to work in other apps, and screenshots are made smaller first so they use less of the agent's context. It is off by default, is never offered while planning, and asks before each use unless one of your rules allows it.
- There is a new Vision model setting beside the model choices in Settings. Messages with pictures go to the model you pick there, so a model that only reads text no longer fails when you attach an image.

### Changed

- Computer use screenshots are now taken at the screen's full size instead of being shrunk first, so the agent sees the screen as it is and clicks where it sees things. Settings → Permissions no longer mentions the old smaller size.
- Settings → Plugins is now called Settings → Hooks.
- A scheduled run missed while Patchwork was closed still starts when Patchwork opens, but only if it was due within the last day. An older one is now skipped and shows up in the task's history.
- A scheduled task for a project now waits until a reply already running in that project has finished, instead of starting at the same time.
- Claude and Codex are now asked to keep a checklist as they work through a task with several steps, so the Tasks badge above a reply fills in more often. OpenCode's own checklist now shows in the Tasks badge too.
- When you type a slash after other text in the chat box, the slash command menu now lists Patchwork's own commands, such as model and plan, not only the agent's. Picking one of Patchwork's commands there clears everything you had typed, because those commands only work as a message on their own.
- If a reply was cut off when Patchwork closed, it now ends with an error. Before, Patchwork sent the agent a message on the next launch telling it to carry on.

### Fixed

- When you copy a reply that contains a diagram or an HTML artifact, the copied text now includes each one's source. Before, they were left out of what you pasted.

### Removed

- Plugins no longer add skills or MCP servers. Add those in Settings → Skills and Settings → MCP Servers instead.
- Patchwork no longer comes with the Patchwork Review plugin. If you already had it, its review-diff and scheduled-report skills are gone.
- Chats and tasks are no longer compacted on their own while they sit idle. This used to add a compact message you never sent. The Compact idle tasks and Compact above settings are gone.

## [0.10.32] - 2026-10-28

### Added

- Claude Code, Codex and OpenCode can now start your custom agents from Settings → Agents as subagents by name, each with its own instructions, so an agent like a docs lead can hand work to your other agents. A subagent uses the model its agent names when the chat's Claude Code, Codex or OpenCode has that model, and the chat's model otherwise.
- Settings → Agents now has All and Primary filters at the top, so you can show only your primary agents.

### Changed

- Settings → MCP Servers, Agents and Skills now show one row per item instead of a grid of cards, so long lists stay easy to scan. Each row shows its badge, name and a one-line description next to its actions. A skill's file location and an agent's own name now show when you hover over its name. Add server, New agent and Open folder moved to the top, next to search.
- Agent Management in Settings is now called Agents, and it sits right under MCP Servers.

### Fixed

- Subagents started by Codex now show in the chat as Agent steps, each with a thread of its own, the way Claude's do. Before, a Codex subagent didn't show at all, its reply could end up in the main reply, and its finishing could end the whole turn early.

## [0.10.31] - 2026-10-28

### Fixed

- Choosing a section in Settings no longer makes its highlight shrink. The side menu now always keeps room for its scrollbar, so its rows keep the same width from the start instead of narrowing after you pick one.

## [0.10.30] - 2026-10-28

### Added

- You can now write your own agents and summon one by typing & and its name in the chat box, such as &reviewer, so that message follows the agent's instructions. You can summon several agents in one message, and a project can keep its own agents, which take the place of any with the same name.
- An agent can name a model, and summoning it switches the chat to that model if the chat's coding agent offers it. An agent marked primary stays the chat's agent for every message until you remove it with the × next to its name in the chat box.
- The new Settings → Agent Management lists your agents with each one's title, description and model, and tags the primary ones. The list stays up to date as you add, edit or remove agents. It opens an agent for editing, can create a new one for you to fill in, and shows where agents are kept, both for all chats and inside a project.
- Settings → Shortcuts has a new Sigils tab where you can change the symbol that opens each menu in the chat box: @ for files, $ for skills, & for agents and / for commands. Pick another symbol, such as # or !, and the menus and Settings show it, while your messages still reach the agent with the usual symbols.

### Fixed

- Settings no longer stutters while an agent is replying in the background. Before, every word that streamed in made the open settings page redraw, so hovering and clicking could lag.
- Every spinner now turns in step with the others, also when it shows again after being hidden, such as a working chat's spinner in the sidebar when you hover its row or expand its folder. Before, a spinner that showed again after being hidden, or that was added while hidden and shown later, could turn out of step with the others.

## [0.10.29] - 2026-10-27

### Changed

- In Settings → Tokens → Claude compacts at, the first option is now called Default instead of Claude's own. It works the same way as before and leaves compacting to Claude.

### Fixed

- Selecting a whole code block in a reply, for example with a triple-click, and copying it now pastes just the code. Before, the code could come out wrapped in code fences.

## [0.10.28] - 2026-10-27

### Added

- Settings → Chats and threads is a new page under General. "Click answers twice to send" is there now. It used to sit at the bottom of CLI Providers.

### Changed

- Settings → Updates now lists only the three newest releases instead of every release.

### Fixed

- When you select code in a reply and copy it, only the code is pasted now, just like with the Copy button. Before, the pasted code could come wrapped in code fences.

## [0.10.27] - 2026-10-27

### Added

- Settings → Agents → Click answers twice to send brings back the old way of answering an agent's question, where the first click only picks an answer.

### Changed

- Clicking an answer to an agent's question now sends it at once. Before, it took two clicks.
- Ask rules in Settings → Permissions now make the agent wait for your answer in every access mode except Full Access, even for calls the mode would otherwise run on its own. Before, they only took effect when the agent stopped to ask you first.
- Agents can read their skills folders without asking, so your skills keep working when reading other folders has to be asked about or is blocked.
- An agent's questions and permission requests now show up in its reply at the point where they were asked, instead of collecting at the bottom. Answered questions stay in view when a finished reply folds up.
- Claude now compacts a working task once its context reaches 200k, instead of waiting until the model's window is almost full. Settings → Tokens → Claude compacts at → Claude's own brings back the old behavior.

### Security

- Deny rules in Settings → Permissions, and a deny default you set for a kind of request, now block matching tool calls in every access mode, Full Access included. Before, in Full Access or any mode that ran a call on its own, a command, edit or read you had blocked could still run. Now the agent is told the call isn't allowed, and its reply carries on without it.

## [0.10.26] - 2026-10-27

### Changed

- An image you paste into the chat box now keeps the name it was copied with, such as a screenshot's file name, the same as when you drag it in. Before, every pasted image was called "Pasted image". On Wayland, this also covers images from apps like KDE's screenshot tool that suggest a file name when you copy.

## [0.10.25] - 2026-10-27

### Added

- You can now paste files and folders you copied in your file manager into the chat box. They go in at the cursor, the same as when you drag them in.

### Fixed

- Pasting a screenshot or another copied image into the chat box now attaches it on macOS, Windows and Linux. Before, this only worked on Linux under Wayland.

## [0.10.24] - 2026-10-27

### Fixed

- On Linux in a Wayland session, pasting a screenshot or other copied image into the chat box now attaches it, the same as dragging it in. Before, the paste did nothing.

## [0.10.23] - 2026-10-27

### Fixed

- Sending two steers right after each other no longer leaves an empty extra reply stuck on Thinking under the second one. When the agent picks up both steers at once, the chat now shows one reply that answers them both.

## [0.10.22] - 2026-10-27

### Changed

- Settings → Updates now lists every release instead of only the newest one. Each release has a row showing its version and date. The newest release starts open, and you can click any row to show or hide its notes.

## [0.10.21] - 2026-10-27

### Changed

- Behind-the-scenes improvements, with nothing new to see.

## [0.10.20] - 2026-10-27

### Added

- Ctrl+1 opens the sidebar on Tasks, Ctrl+2 on Changes and Ctrl+3 on Archived (Cmd on a Mac). They are listed in Settings → Shortcuts on the Sidebar page, where you can change them, and the icons on the left show their key when you hover them.
- Settings → Permissions has a Restore defaults button on the Everywhere rules. It puts back the starting rules you deleted, such as the one that lets ls run without asking, and resets the ones you changed, such as rm switched to Allow. Rules you added yourself stay as they are. The button is greyed out when there is nothing to restore.
- Restore defaults leaves out a starting rule when a rule you added yourself already covers the same command, so your own rule stays in charge.

### Changed

- Copying part of a reply now copies it as Markdown, so headings, lists, quotes, tables, code blocks, bold text, inline code and links keep their formatting when you paste them into the chat box or another app. Pasting into another app, such as an editor or a terminal, brings the Markdown marks along: the hash signs before headings, the dashes before list items, the asterisks around bold text, and links written out with their address. In the chat box, lists, tables and code come in as blocks, and headings and quotes as the lines they were written as. Before, a copy kept only the plain text.
- Copying from inside a code block in a reply still copies the code exactly, without any marks.
- The list on the left of Settings is now in four groups with small headings: General, Agents, Projects and System. Before, all fifteen pages were in one long list. The list scrolls when the window is too short for it.
- The small Copy button, on code blocks and in other places that use it, now says "Couldn't copy" when a copy fails, instead of doing nothing.

### Fixed

- On Linux with Wayland, the Copy button on code blocks now copies when another app was in front. Before, the click only brought Patchwork forward and the copy was refused without a word. The same fix covers copying a plan, copying in the file panel, and copying in the terminal.

## [0.10.19] - 2026-10-27

### Added

- The Allow button on an approval now has a menu: Allow once, Always allow in this project (or in Chats, for chats without a project), or Always allow everywhere. It shows what it will save, such as the folder or the command, and the button offers the choice you picked last time for that kind of request. Once a folder, command, website or MCP server is always allowed, Patchwork answers later requests like it for you, including ones already waiting, so you no longer click Allow again and again for the same folder.
- Settings → Permissions lists the rules for everywhere, for chats, and for each project. You can switch each rule between Allow, Ask and Deny, edit it, move it to another project or to everywhere, delete it, or add your own. You can also set what each kind of request gets when no rule matches: editing files, running commands, working outside the folder, using the web, and MCP tools.
- Requests a rule answered show as a single "Auto-allowed" line in the chat instead of another card. Click "Auto-allowed" or "Always allowed" to open the rule in Settings → Permissions or to have it ask again next time. Click "Allowed" on an approval you answered by hand to save a rule for it afterward.

### Changed

- Commands that only read, such as ls, cat, grep and git status, now run without asking from the start. Commands that delete, run with more access, or rewrite history, such as rm, sudo, git push and git reset, keep asking even when another rule allows them. These are starting rules in Settings → Permissions that you can change or delete.
- Commands that send their output to a file or run another command inside them still ask each time, even when a rule allows the command.
- Repeated approvals of the same thing now fold into one card in the chat, such as "Denied ×3".

## [0.10.18] - 2026-10-27

### Fixed

- Spinners that show at the same time now turn together, such as when two background tasks are running in a chat. Before, each spinner started its turn when it appeared, so they were out of step with each other.

## [0.10.17] - 2026-10-27

### Added

- Files you mention with @ in a message you've sent now show in the chat as the same highlighted chip you see in the chat box, and clicking one opens your file manager with that file selected. This works for files inside and outside the project. Before, the mention was plain text you couldn't click.

### Changed

- In Settings, Skills now sits right below MCP Servers in the sidebar. Before, it was further down, between Terminal and Projects.

## [0.10.16] - 2026-10-27

### Added

- When a newer version of Patchwork is available, Settings → Updates now shows what is new in it, above the notes for the version you have installed. You can read what changes before you restart to update.

## [0.10.15] - 2026-10-27

### Added

- Settings → Skills now shows each skill as a card with its name, file, description, an Edit button that opens it in your editor, and an on/off switch. Filter by On or Off, or search by name and description. Skills you add, edit, or delete in the skills folder show up right away, without restarting Patchwork.

## [0.10.14] - 2026-10-27

### Changed

- Every loading indicator now uses the steady spinner from the thread list: plan steps, background tasks, the tasks badge, steps in a reply, plans loading, and the setup screens for agents and imports. The old one rotated and looked like it shook.

## [0.10.12] - 2026-10-27

### Added

- Settings → Updates now shows what changed in the version you have installed.

## [0.10.11] - 2026-10-27

### Added

- Right-click a chat or task and choose Export to… to save its whole conversation as a Markdown file wherever you like.

### Changed

- The spinner beside a working chat in the sidebar and in the status bar no longer looks like it shakes. The ring stays still and only an arc runs around it.
- Chat titles in the sidebar now line up with the Chats label above them, and longer titles show more before they are cut off.
- Empty sidebar sections, such as No chats yet or Nothing archived, take less room, and the Archived section has the same header style as Changes.
- The sidebar's section labels sit closer to the lists under them, so more of each list fits.

### Other

- When several rows in the sidebar are highlighted one after another, a small gap now keeps them apart, so each row is easy to tell from the next.

## [0.10.10] - 2026-10-27

### Changed

- Update from updates.patchworkeditor.com and check each update's signature

## [0.10.9] - 2026-10-27

### Added

- Draw the window with the GPU again, cutting CPU use during animations
- Add Criterion benchmarks for parsing and saving streamed events

### Changed

- Update chats in the background once a second while they stream

### Fixed

- Stop the composer and bars re-rendering while a reply streams

### Other

- Batch terminal output so noisy commands stop flooding the window
- Skip the notification settings lookup for each streamed token
- Turn off the webview's Reload menu on right-click
- Save tool events without a disk sync each time

## [0.10.8] - 2026-10-27

### Added

- Add a terminal tab list beside the terminal

## [0.10.7] - 2026-10-27

### Added

- Let a terminal tab be killed from its right-click menu

### Fixed

- Fix desktop notifications showing no Patchwork icon

## [0.10.6] - 2026-10-27

### Fixed

- Stop the open chat's highlight border being cut off on the right

## [0.10.5] - 2026-10-27

### Added

- Let picked files go in line in the message box

## [0.10.4] - 2026-10-27

### Added

- Show images and dropped files above the sent message again
- Let API agents look at images with read_file

## [0.10.3] - 2026-10-27

### Added

- Let images go anywhere in a message
- Let DeepSeek read attached images

## [0.10.2] - 2026-10-27

### Fixed

- Stop skill and goal chips making the message box taller

## [0.10.1] - 2026-10-27

### Added

- Let skills, commands and dropped files go anywhere in a message

## [0.10.0] - 2026-10-26

### Added

- Add MCP servers for API and local models, and show the ones Claude Code and Codex use

## [0.9.9] - 2026-10-26

### Fixed

- Stop the terminal spiking CPU and ghosting while the window resizes

## [0.9.8] - 2026-10-26

### Added

- Add generated chat and task titles, with a setting to turn them off

### Changed

- Make the sidebar tree more compact and readable

### Fixed

- Fix queued messages waiting for Send after a turn finishes

## [0.9.7] - 2026-10-26

### Fixed

- Stop the terminal from lagging and redrawing while the window resizes

## [0.9.6] - 2026-10-26

### Other

- Write the window log to a window folder

## [0.9.5] - 2026-10-26

### Added

- Add a terminal and Output panel, and keep debug logs in a log folder per session

## [0.9.4] - 2026-10-26

### Added

- Let OpenCode's questions be answered again
- Add a Logging section with an agent activity log

## [0.9.3] - 2026-10-26

### Added

- Add a Default choice to Compact above that follows Claude's compact point

### Other

- Give every default model dropdown the same width

## [0.9.2] - 2026-10-26

### Changed

- Use DeepSeek's documented base URL without /v1

### Other

- Open the sidebar width menu from anywhere on the sidebar

## [0.9.1] - 2026-10-26

### Other

- Keep Claude running between messages so its context stops filling up

## [0.9.0] - 2026-10-26

### Added

- Show what each reply's turn changed in its files card, after a commit too
- Let the sidebar be resized from its right edge, remembered and locked

### Changed

- Align the Changes sidebar's file rows, counts and icons

## [0.8.9] - 2026-10-26

### Added

- Add skills from a Patchwork skills folder that every agent loads

### Fixed

- Fix the editor opening behind other windows from Open in editor on KDE

## [0.8.8] - 2026-10-26

### Other

- Match the API provider model checkboxes to the app's own checkbox style

## [0.8.7] - 2026-10-26

### Fixed

- Stop a turn when the agent repeats the same tool call 8 times in a row

## [0.8.6] - 2026-10-26

### Added

- Allow plain http:// base URLs for API providers on any host

## [0.8.5] - 2026-10-26

### Added

- Show OpenCode tool calls with their real start time
- Show each file a reply changed, open it from the chat, and mark deleted files

### Changed

- Improve file watching and git refreshes, and credit a reply only with files its own tool calls changed

### Fixed

- Fix reply file paths that kept a leading ./ or a project root with a trailing slash

## [0.8.2] - 2026-10-25

### Other

- Keep the reply's changed files and the Changes view current while the agent works

## [0.8.1] - 2026-10-25

### Added

- Let users set how often Patchwork checks for updates

## [0.8.0] - 2026-10-25

### Changed

- Tighten the version badge corners

### Other

- Round the version badge into a rectangle instead of a pill
- Attach multiple files and folders from the composer

## [0.7.1] - 2026-10-25

### Removed

- Remove default models from the DeepSeek preset

## [0.7.0] - 2026-10-25

### Added

- Add API providers for DeepSeek and OpenAI-compatible endpoints

## [0.6.10] - 2026-10-25

### Other

- Keep an updated AppImage's old library paths out of agents
- Import OpenCode 2.x conversations and log import scans

## [0.6.9] - 2026-10-25

### Fixed

- Fix release builds failing to sign the update files

## [0.6.8] - 2026-10-25

### Changed

- Update Patchwork from GitHub releases without a signing key

## [0.6.7] - 2026-10-25

### Other

- Ease the update card into place

## [0.6.6] - 2026-10-25

### Added

- Show a card in the top right when an update is ready

### Other

- Run agents, git, and links with the user's own environment
- Stream Claude's reasoning and show when it retries a request

## [0.6.4] - 2026-10-25

### Changed

- Update Patchwork on its own from GitHub releases

## [0.6.3] - 2026-10-24

### Other

- Offer and run OpenCode's slash commands from the composer

## [0.6.2] - 2026-10-24

### Other

- Keep the token totals line inside the composer's edge

## [0.6.1] - 2026-10-24

### Added

- Show the thread's context and token totals once, above the composer

## [0.6.0] - 2026-10-24

### Added

- Add a choice of app icon color ways

## [0.5.2] - 2026-10-24

### Added

- Show the archive as a project tree that keeps each task's folder and place

## [0.5.1] - 2026-10-24

### Other

- Ship the app icon as a single logo.png plus the Windows icon.ico

## [0.5.0] - 2026-10-24

### Changed

- Replace the app logo with the patchwork cube

## [0.4.13] - 2026-10-24

### Changed

- Make pasted sentences go in as paragraphs instead of a code block

### Other

- Send an agent question's answer by clicking the highlighted option again

## [0.4.12] - 2026-10-24

### Fixed

- Fix pasted text getting the wrong syntax highlighting language

## [0.4.11] - 2026-10-24

### Other

- Send an agent question's answer with a double-click

## [0.4.10] - 2026-10-24

### Fixed

- Fix the code block language picker being cut off in the composer

## [0.4.9] - 2026-10-24

### Added

- Show why a reply was blocked by a safety classifier
- Let a project's folder be changed when it was moved or deleted
- Show a finished Claude goal as complete, and clear the banner on Clear goal
- Show the app version in the toolbar, and keep package versions in step with releases

### Fixed

- Stop agents being killed for memory the desktop was low on

### Other

- Clear goals quietly, without a working row or chat bubble
- Underline reply links and open them in the system browser
- Flash a project when its folder is added again, and tell same-named projects apart
- Paste terminal output as one code block, and fix composer select-all and bubble spacing
- Detect the language of pasted code, and attach long pastes as files

### Removed

- Drop a finished goal's banner when the next message is sent

## [0.4.2] - 2026-10-23

### Added

- Allow connecting both agents; fix icon button alignment
- Add chats without a project
- Show threads as a tree: standalone chats plus per-project tasks
- Add Claude and Codex conversation import
- Add Prettier with format scripts for apps tsx files; add commit rule
- Add per-thread access modes with approval prompts; redesigned thread cards
- Add Tailwind v4 alongside the existing CSS
- Add -webkit-user-select so the UI stops being selectable on WebKitGTK
- Show one highlight in the model picker
- Add build:appimage script to the root package.json
- Show changed files in the sidebar's Changes view, not the chat
- Show subagent lineage in the chat's top-right corner
- List every file of a reply in Show changes, not only uncommitted ones
- Show the lineage card while the reply is working
- Let the browser keep the scroll position when rows above change height
- Show the agent as running only while its subagents run, and nest subagents under their spawner
- Render more chat rows ahead of the viewport
- Show Claude usage from its own rate-limit reports, not only the endpoint
- Add folders inside projects; drag tasks into them
- Animate sidebar open/close; draw drop lines between rows
- Reopen the last thread; ghost-free sidebar tweaks; chunk splitting
- Remember which projects and sub-folders are collapsed
- Render replies as Markdown and compose in Tiptap; add choice panel
- List Antigravity models from the manifest
- Show agent reasoning, live actions, and how long replies ran
- Track Claude token usage per reply and warn on large cold sessions
- Show compaction in the chat and keep drop highlight over folders
- Show composer quote lines as a bar with the marker hidden
- Add UI checks that measure and screenshot the running dev session
- Animate archiving and mark running goals in the sidebar
- Let Ctrl+W step through chats the same way as tasks
- Add build and release scripts and a fixed-name AppImage
- Show the Patchwork icon in the local build's title bar
- List the Space side panel shortcut under Sidebar
- Show replies as an ordered timeline and let agents ask questions
- Show the OpenCode logo in the import picker
- Add a magic wand to sort a project's tasks into folders by provider, with undo
- Draw only the visible part of large diffs and files
- Add a heavy-load profiling check
- Add legacy models to the model picker and show the prompt mode in the status bar
- Draw the dev session frame without slowing animations
- Add restorable file checkpoints and continue turns cut off by a restart
- Add a Clear goal button and mark the chosen send mode
- Let a chat go idle while commands the agent left running keep going
- Add OpenCode as a fourth agent
- Add a project by dropping its folder on the sidebar

### Changed

- Rename AgentIcon to ProviderLogos and wire branded SVG logos
- Rename the AppImage script to appimage
- Align the composer with the message column by the scrollbar width
- Make the composer span the full width of the chat
- Describe access modes without comparing them to another app
- Sidebar: sub-folders, folder task button, and spacing
- Sidebar: tighten the gap between a project and its first sub-folder
- Sidebar: drop a task above the first task of a sub-folder
- Sidebar: search bar, usage separator, and shortcut legibility
- Polish the sidebar change list and status bar
- Sidebar: align sub-folders with projects; tighten thread cards
- Choice panel: highlight with number or arrow keys, send with Enter
- Improve composer markdown, command palette, and reload
- Tighten spacing above sub-folder tasks
- Move the project dropdown into the header and drop the branch label
- Use logo.png as the app icon
- Rename the Gemini agent to Antigravity and drop the Gemini CLI fallback
- Move the sidebar time and spinner next to the archive button
- Align the sidebar project chevron with the Projects heading
- Improve selecting and reordering in the Projects tree
- Use the login shell as the default shell for agents
- Improve chat queue and goal workflows
- Make the settings dialog bigger

### Fixed

- Stop the chat following streamed output to the bottom
- Fix /goal across agents; add Antigravity CLI, thinking levels, and live tool/subagent rows
- Fix chat list rows, sidebar overflow, and composer drop line
- Fix sidebar row squashing and add hover and spacing to tasks
- Stop Antigravity usage from stalling other refreshes
- Stop Ctrl W from removing the open chat and update the shortcut wording
- Stop any thread's turn and leave its goal paused
- Fix the Windows and macOS release builds

### Other

- Scaffold Patchwork: Tauri 2 + React shell, shared contracts, theme tokens
- Build Patchwork ADE: agent runner, git workspace, onboarding, IDE workspace, canvas
- Keep agent order fixed when changing the default agent
- Pick models per agent from one grouped picker
- Fixed settings installed status
- Reorganize app into apps/desktop pnpm workspace
- Split into web/server/desktop apps; add Gemini, imports, usage, SQLite
- Tidy sidebar: search moves into it, larger icons and text
- Center new-thread hero with composer, live Claude plan, roomier sidebar cards
- Truly center the new-thread layout; even composer padding
- Import chats without a project as chats, not projects
- Right-click to rename or remove projects, tasks and chats
- Shorten project remove confirmation
- Import conversations whose folder is gone as chats
- Hide sub-agent conversations from imports; show a count instead
- Don't count Patchwork's own chats as importable conversations
- Ask before removing a project with the native dialog; cache the live Claude plan
- Confirm before removing a chat or a task
- Brighten sidebar section labels and empty-state notes
- Put element base rules in the Tailwind base layer
- Convert component CSS to Tailwind utilities
- Fetch the model manifest from the private repo instead of bundling it
- Read Codex models from the model manifest too
- Read the manifest token from a git-ignored .env
- Start the model picker on the current model and make results padding symmetric
- Attach files, folders, and images by dragging them into the chat
- Pin a reply's files when opening Show changes; center the chat column
- Nest subagent actions under their agent, add image thumbnails and bulk apply/reject, and test the web app
- Keep a reply's committed files in the Changes view's pinned group
- Stream Claude replies token by token instead of in whole blocks
- Virtualize the chat list with TanStack Virtual, following the example
- Position virtualized chat rows with their measured offset
- Revert the virtualized chat list; the chat pane rendered blank
- Virtualize the chat list following the TanStack virtual chat example
- Stream agent text to the UI without a database write per token
- Stabilize the virtualized chat list while scrolling and streaming
- Hide the lineage card once no subagent is running
- Keep virtualizer callbacks stable and place rows with top, not transform
- Share one empty changes list so streamed replies don't re-render rows
- Revert "Let the browser keep the scroll position when rows above change height"
- Read Codex rate limits from the end of each rollout
- Stream Codex rollouts when scanning imports
- Steer a running turn when a message is sent during it
- Answer steering messages below them, queue what can't steer, add /goal
- Rebuild the lineage card, with per-subagent stop
- Recall earlier messages in the composer with Up and Down
- Keep steering open while Claude waits on a background subagent
- Drag to sort sidebar rows; left-align chat; fix hover size in Changes
- Nudge the header project dropdown 2px left
- Give composer quote lines more space before their text
- Format markdown as it is typed and add a composer format bar
- Reload the canvas when project files change on disk
- Restyle the sidebar's Collapse all and focus the composer on Tab
- Name the local AppImage without the version
- Install the local AppImage to a stable path with a launcher
- Pick the shell agents run commands in from a new Environment settings section
- Label shell commands with the chosen shell and tell Claude which shells exist
- Queue messages behind a running turn and add a steer or queue toggle
- Archive chats instead of deleting them and add Ctrl N for new chats or tasks
- Tidy sidebar rows, hide the composer formatting bar when narrow, and fit chat badges
- Paste images from the clipboard into the chat
- Lighten the top-level project folder icons and dim the sub-folder icons
- Highlight a slash goal only at the start of the draft
- Refocus the composer when a goal or turn ends
- Focus the composer when a chat opens
- Hide the composer caret when the composer is not focused
- Select and delete rows with Ctrl A and Ctrl click, and add a shortcuts page
- Archive the open chat with Delete and unfocus the composer on Esc
- Keep the chat jump button hidden at the bottom and stop sidebar shifts
- Archive the open chat with Ctrl W alongside picked chats
- Archive the open chat with Ctrl W only while the compose box is not active
- Pad and indent the sidebar project rows and folders
- Give the selected Tasks tree row more top and bottom padding
- Select the next task when archiving and make the tree selection visible
- Lock the composer while the choice picker is open
- Close to the system tray and notify when goals and tasks finish
- Formatting
- Removed app image build from scripts
- Title threads started with /goal by their objective
- Widen the sidebar and startup window and tighten task highlights
- Keep runaway agents from taking the app down with them
- Toggle the side panel with Space outside text fields
- Cap agent memory and stop stuck goals and replies
- Keep subagents alive through a steer and add subagent and plan cards
- Restore the 16px gap between the composer and the status bar
- Paste multi-line text into the composer as a code block
- Match the Plan chip icon size to the other composer chips
- Keep the chat at the bottom when a reply starts after a send
- Give agents the login shell's PATH
- Cut CPU use while a reply streams
- Open chats at the bottom without bouncing
- Name the installed launcher Patchwork
- Keep dismissed goals and queued messages from returning
- Smooth composer strips and fix formatted message recall
- Format the tasks badge so the release format check passes
- Steer the queued message with Ctrl+Enter while its strip is open
- Smooth the running spinner and goal borders and add a frame-rate check
- Import OpenCode conversations as threads
- Position context usage below turn duration
- Constrain slash command menu and improve navigation
- Start a new Codex thread when the saved one never got a first turn
- Load each task's full history only when it opens
- Re-parse only the growing end of a streaming reply
- Keep focus in the task list when a task opens from it
- Collapse very long pasted messages
- Open settings instantly, even right after startup
- Walk multi-line composer drafts line by line with Up and Down
- Run shortcuts as commands with context rules and remap them in Settings
- Bring back the paged shortcuts pane with descriptions and click targets on the keys
- Label the prompt mode in the status bar and even out its spacing
- Split persistence into modules and keep migrations as numbered SQL files
- Frame the dev session in yellow and black hazard stripes
- Smooth opening and closing large sidebar folders
- Keep Esc and Ctrl+A out of the remappable shortcuts
- Set goals from messages with images and follow AGENTS.md in the Rust code
- Open chats at the bottom and show the /goal chip in sent messages
- Redesign the usage popup as provider tabs with ring gauges
- Rewrite the README and add an MIT license
- Open and scroll to a task in the sidebar when it is picked from search
- Step through search results in the order they are shown

### Removed

- Remove duplicate settings button from the toolbar
- Drop toolbar thread title; clearer clickable cards with flush-right logo
- Remove the tests and add a rule against writing them
- Drop git status from the Changes view; mark edited files with an icon
- Drop bulk Apply/Reject under full access; right-align change counts
- Remove the local AppImage install script
- Remove several picked chats, tasks, projects, and folders at once
- Drop the hover tooltip on project sub-folder rows
- Drop the path tooltip on project rows
- Remove the integration toggles that did nothing
