# Occitan Stack — Dispatch Processing Standard

## What this document is

The canonical standard for how a component agent handles a dispatch received on
`occitan.dispatch.<component>`. It makes dispatch handling **idempotent** across
re-dispatches and pod restarts, and makes silently dropped dispatches **detectable**.

It applies to all eight component agents: `fondament`, `farga`, `gardian`, `amassada`,
`charradissa`, `nervi`, `caissa` and `cor`. Each agent's definition carries a short
"Dispatch processing" section pointing here.

## Why it exists

NATS JetStream gives at-least-once delivery. Exactly-once effects require idempotent
processing at the application layer (the same conclusion Temporal, Celery, AWS Step
Functions and the NATS documentation reach). The 2026-07-04 dream re-dispatched 15 tasks
that a Nervi parse bug had silently dropped. Without a standard check, a component that
had already finished a task could open a second PR for the same issue.

State lives in Farga, consistent with A-1 (episodic identity: reconstitute from Farga)
and A-6 (Farga is the single source of truth). Farga survives pod restarts, so a
restarted agent can tell what it has already done.

## The two signals

Each is a Farga signal written by the component agent. `<component>` is the agent's own
component name (for example `nervi`).

| Source | When | Content |
|---|---|---|
| `<component>-dispatch-ack` | On begin, before any PR is opened | `Processing dispatch <msg_id>: <task_summary>. seq=<nats_seq>` |
| `<component>-dispatch-complete` | After acting | `<msg_id> -> PR #<n> opened` or `<msg_id> -> issue #<n> closed` |

`<msg_id>` is the NATS deduplication key (`Nats-Msg-Id` header) the dispatcher set when it
published the dispatch via `nervi_publish(..., msg_id=...)`, by convention
`dispatch-<component>-<issue>-<date>` (ADR-N-002). `nervi_subscribe` returns it on each
message as `msg_id`, or `null` when the publisher set none. `<nats_seq>` is the JetStream
stream sequence of the message. `<task_summary>` is one line.

When `msg_id` is `null`, write `unknown` in its place. The `seq=` part of the ack still
identifies the message, so the signal remains useful.

---

## Procedure

For every message pulled from `occitan.dispatch.<component>`:

1. **Pre-check.** Search Farga for a `<component>-dispatch-complete` signal whose content
   contains this message's `msg_id`. If one exists, log "already completed, skipping",
   ack the NATS message, and do not act.
   - When `msg_id` is `null`/`unknown` the check cannot match on it. Do not skip on a guess:
     treat the dispatch as new unless an open PR or closed issue already satisfies the
     task as written, and say so in the ack summary.
2. **Ack on begin.** Write the `<component>-dispatch-ack` signal *before* opening any PR
   or making any change.
3. **Act.** Do the work. Normal PR flow applies (review request, no self-merge).
4. **Complete.** Write the `<component>-dispatch-complete` signal once the PR is open or
   the issue is closed.
5. **Ack the NATS message** after step 4, not before.

A crash between steps 2 and 4 leaves an ack with no complete signal. On redelivery the
pre-check finds no complete signal and the agent resumes. The ack also tells the next
run that work started; check for an existing branch or PR before opening another.

## Acknowledgment window: possibly dropped

A dispatch published to `occitan.dispatch.<component>` should be matched by a
`<component>-dispatch-ack` signal in Farga within **10 minutes** (N = 10, set by
Pierre-Luc).

If no ack appears in that window the dispatch is **possibly dropped**. It is not proven
lost: the consumer may be down or slow. Guilhem checks for unmatched dispatches during
dream synthesis and re-dispatches where needed. Because of the pre-check above,
re-dispatching a task that was in fact completed is harmless.

To tell "consumer not bound" from "consumer behind", use the `nervi_dispatch_lag`
Nervi MCP tool. For `occitan.dispatch.<component>` it reports per-durable-consumer
`num_pending`, `num_ack_pending`, `last_delivered` and `last_acked`, plus totals.
`verifiable: false` means no durable consumer is bound, so absence of an ack proves
nothing about delivery.

## Protected paths

This document lives under `definitions/fondament/`, a CODEOWNERS-protected path. A PR that
changes it must be opened as a draft and needs Pierre-Luc's approval to merge.
