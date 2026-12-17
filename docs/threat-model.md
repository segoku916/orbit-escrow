# OrbitEscrow — threat model & design notes

Scope: one Soroban contract holding SEP-41 tokens for agent↔human micro-tasks.
Testnet hackathon build; no mainnet funds. Written by a bug-bounty hunter —
the contract is deliberately small so every fund path can be enumerated.

## Fund-flow invariant

Locked funds can leave the contract through exactly four doors, each with a
fixed destination taken from the stored escrow (never from caller input):

| Door | Caller | Destination | Precondition |
|---|---|---|---|
| `release` | agent | worker, 100% | status = Submitted |
| `claim_auto_release` | worker | worker, 100% | Submitted + review window elapsed |
| `resolve(bps)` | arbiter | worker `bps`, agent remainder | status = Disputed, bps ≤ 10 000 |
| `refund` | anyone | agent, 100% | Funded + deadline reached |

There is no admin key, no upgrade function, no sweep/withdraw, and the
arbiter can never pay itself. A compromised arbiter can only mis-split a
disputed task between its two parties.

## Auth model

- `create_task`, `fund`, `release`, `cancel`: agent `require_auth`.
- `submit_work`, `claim_auto_release`: worker `require_auth`.
- `resolve`: arbiter `require_auth`.
- `dispute`: caller must be agent or worker, with `require_auth`.
- `refund`: permissionless by design — destination is fixed to the agent, so
  a third-party trigger cannot steal, only unstick.

Parties must be three distinct addresses (agent ≠ worker ≠ arbiter), checked
at creation, so no one can be their own counterparty or judge.

## State machine safety

- Every transition checks the current status first; terminal states
  (Released / Resolved / Refunded / Cancelled) have no outgoing transitions,
  so double-release and release-after-refund are impossible (unit-tested).
- Status is persisted **before** token transfers
  (checks-effects-interactions), so even a hostile token contract re-entering
  would find a terminal status.
- Amounts are `i128`; the arbiter split multiplies before dividing
  (`amount * bps / 10_000`) and the agent remainder is `amount - worker`, so
  rounding dust goes to the agent and the total always equals the lock.
- `review_window` is bounded (1s–30d) and the deadline must be in the future
  at creation. Ledger timestamp is the only clock.

## Agent-specific risks & mitigations

- **Agent goes offline after funding** → worker still gets paid via
  auto-release; agent's funds aren't trapped either (refund path).
- **Agent never funds** → task sits in `Created`; worker should check status
  is `Funded` before starting work (the UI and `get_task` expose this).
- **Worker submits garbage proof** → agent disputes within the review
  window; arbiter splits. The review window is the agent's protection —
  agents should pick one they can actually monitor (or automate review).
- **Sybil reputation** → counters are per-address and cheap to reset; they are
  a weak signal, not identity. Real deployments would weight by completed
  volume and counterparty diversity.

## Known limits (v1, honest list)

- One worker per task, fixed at creation; no open bidding/claiming yet.
- Proof is a hash/URL string — verification quality is off-chain (agent or
  arbiter judgment). The contract guarantees payment rules, not work quality.
- No partial/milestone payments; dispute split is the only partial path.
- Token choice is per-task and unchecked — parties must agree the SAC address
  is the real XLM/USDC contract before funding (UI defaults to native XLM).
- Storage TTLs are extended on write; very old terminal escrows may archive
  and need restoration to read — funds are never at risk, only readability.
