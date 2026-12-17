# Answering approvals and questions

status: verified 2026-12-17 at 58e02c1c

Input: an agent asks for permission or an answer -> Movement -> Output: the answer reaches the
agent, or is recorded and sent as a new turn.

## Steps

An agent that wants permission, or an answer, sends a request the turn then waits on
(`crates/patchwork-services/src/core/orchestration/approvals/`). The user's answer normally goes back down the
process's stdin, or through the hook waiter, and the turn carries on.

- **When no turn is waiting** (`answer.rs`, `answer_in_new_turn`). The app closed under the request,
  or the reply it belonged to was stopped, and the request is still on screen above the composer.
  The answer is recorded on the stored approval either way, so the card stops asking. For a
  question, its answer is also sent as a message from the user — "My answer to …: …" — which starts
  a new turn. The agent it reaches may be a new session, which is why the answer repeats the
  question it belongs to.
- **A permission request is not resent.** There is no call left to allow, so answering one only
  records the answer.

## If you change this

- Hits: the approval cards above the composer on both apps, and the permission hook Codex and
  Antigravity run (`crates/patchwork-services/src/core/permissions/`).
- Does not hit: the approval rules themselves, which decide whether to ask at all.

See: `crates/patchwork-services/src/core/orchestration/approvals/`
