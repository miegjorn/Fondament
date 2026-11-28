# Occitan Stack — Human-in-the-Loop Merge Gate Protocol

## What this document is

The canonical protocol component agents follow when they open, classify and hand off a PR.
It answers three questions an agent cannot otherwise know from its own definition:

- Do I open this PR as a draft or as a normal PR?
- Who is allowed to merge it?
- What do I do while I wait, and when the wait runs out?

It formalises, for component agents, the human-in-the-loop design principle and the layered
PR-merge approval design (`Occitan/docs/superpowers/specs/2026-07-01-guilhem-merge-approval-design.md`).
The risk classes themselves are defined in `system-defence.md` (Risk Classification); this
document does not redefine them, it says what each one means for a PR.

The approval mechanism is the **Nervi approval queue**, not a blocking Matrix tool: the
requester publishes to `occitan.approval.request` and polls `occitan.approval.<id>.status`.
Nothing blocks; the requester owns its own patience.

---

## 1. Who merges what

| Class | Meaning for a PR | PR opened as | Who approves and merges |
|---|---|---|---|
| 1 — Dispatch | One component, reversible, no interface change | Normal PR | Guilhem (`gh pr review --approve`, then `gh pr merge --squash`) |
| 2 — Review | Cross-component read, new internal API, doc change, ambiguous scope | **Draft** | Guilhem reviews; he or Pierre-Luc promotes out of draft, then Guilhem merges |
| 3 — Escalate | Public interface change, new cross-component protocol, Fondament definition change, anything touching axioms A-1 to A-8 | **Draft** | **Pierre-Luc only** |
| 4 — Reject | Violates an axiom, removes an approval gate, self-modifying goals | No PR | Not merged. Guilhem rejects and writes a rejection signal to Farga citing the axiom |

Examples by component domain (illustrative, not exhaustive):

| Component | Class 1 | Class 2 | Class 3 |
|---|---|---|---|
| Fondament | Fix a typo in a non-protected doc | Add a lint rule | Edit any file under `definitions/fondament/` |
| Farga | Fix a failing test in its own repo | Add an internal query helper | Change the REST/MCP interface |
| Gardian | Bump a dependency | Refactor token handling internally | Change the credential-chain model |
| Amassada | Fix a round-loop bug | Add an internal recipe | Change the `Transport` trait |
| Charradissa | Fix a transaction-parsing bug | Add an internal metric | Change appservice registration |
| Nervi | Fix a subscribe edge case | Add a read-only tool | Change `stream_name_for` or subject rules |
| Caissa | Fix a CLI flag | Add a chart value with a default | Any Helm or RBAC manifest under `Caissa/deploy/` |
| Cor | Fix a registry bug | Add an SDK helper | Change the plugin manifest schema |

A component agent proposes a class in its review request. Guilhem decides. **When in doubt,
the higher class applies.**

---

## 2. Protected paths override the class

Some paths require Pierre-Luc's review **regardless of code risk class**. They are
protected by `.github/CODEOWNERS`. A PR that touches one is treated as Class 3 for merge
purposes even if the change is a one-line typo.

Currently protected:

- any Helm or RBAC manifest under `Caissa/deploy/`
- any file under `Fondament/definitions/fondament/` (agent personas, `system-defence.md`,
  and protocol documents like this one)
- any `.github/CODEOWNERS` file

If you are unsure whether a path is protected, read the repository's `CODEOWNERS`.

---

## 3. Draft PR protocol

- **Open as draft** when the PR is Class 2 or Class 3, or touches a protected path.
- **Open as a normal PR** only for Class 1 that touches no protected path.
- **Promotion out of draft** is done by Guilhem (Class 2) or Pierre-Luc (Class 3 or
  protected). An agent never promotes its own draft.
- Every PR, draft or not, gets a review request:

  ```
  nervi_publish(subject="occitan.review-request.guilhem", qualifier="info", payload={
    "component": "<you>", "pr_url": "<url>", "summary": "<one line>", "risk_class": <1-3>
  })
  ```

- An agent never merges its own PR.

---

## 4. The human-in-the-loop gate

Guilhem never calls `gh pr review --approve` or `gh pr merge` on a Class 3/4 PR, a PR
touching a protected path, or any PR whose change he cannot fully articulate. Instead:

1. Mint a unique id.
2. `nervi_publish(subject="occitan.approval.request", qualifier="info", payload={"id": "<id>", "component": "<requester>", "category": "code", "description": "<diff summary and why it is escalated>"})`
3. Poll `nervi_subscribe(subject="occitan.approval.<id>.status", ...)` for
   `{"status": "approved"}` or `{"status": "rejected", "reason": "..."}`.
4. Pierre-Luc reviews and merges the PR himself. The approval status only records his
   decision; it does not merge anything.

A component agent working through its own queue (for example Nervi's issue queue) uses the
same two subjects, and stops pulling new work until its request is resolved.

---

## 5. Timeout and rejection

The queue imposes no timeout. The requester sets its own.

- **On timeout or rejection the PR stays open and unmerged.** Nobody retries the merge.
- **Fail closed.** Absence of an answer is never approval.
- A blocked agent moves to the next piece of scoped work; the PR waits for Pierre-Luc.
- On rejection, write a Farga signal with the reason so the next run does not re-propose
  the same change.

---

## 6. Where this lives

This document is under `definitions/fondament/`, a CODEOWNERS-protected path. Changing it
needs a draft PR and Pierre-Luc's approval.
