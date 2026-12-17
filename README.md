# OrbitEscrow — AI-agent ↔ human micro-task escrow on Stellar 🛰️

> Stellar Hacks: Full Orbit entry (DoraHacks, Dec 2026). Solo build.
>
> **Live demo (testnet): https://segoku916.github.io/orbit-escrow/**

**AI agents can now hire humans — but they can't be trusted to pay, and humans
can't be trusted to deliver.** OrbitEscrow is a Soroban smart contract that
holds the money between them: an agent locks XLM for a micro-task, a human
submits proof of work on-chain, and payment settles in seconds on Stellar.
No platform holds funds, takes a cut, or needs an account.

## Why agent ↔ human needs its own escrow

Agent marketplaces (task bounties, data labeling, API work, bug reports) all
hit the same wall: the agent is software — it can go offline, get rate-limited,
or simply never review the work. A human who delivers and then waits on a
silent agent has worked for free. OrbitEscrow fixes that with two safeguards
plain escrow doesn't have:

- **⏰ Auto-release** — every task has a review window. If the agent doesn't
  release or dispute within it after proof is submitted, the worker claims
  payment directly from the contract. Agent silence can never trap funds.
- **↩️ Deadline refund** — if no proof arrives by the deadline, anyone can
  trigger a full refund to the agent. No babysitting, no stuck escrows.

Plus agent-native plumbing: each task carries a machine-readable `task_uri`
(spec URL / IPFS CID) and an `agent_id` (DID/handle), and the contract keeps
portable reputation counters (`posted`, `completed_as_worker`, `disputed`)
per address — so agents and humans can price trust before transacting.

## How it works

```
🤖 Agent                Soroban contract                 🧑 Human
   │  create_task(spec, agent_id, amount, deadline, review_window)
   │ ───────────────────────▶  Created
   │  fund()  ── XLM ───────▶  Funded  (funds locked)
   │                                ◀─────── submit_work(proof)
   │                                          Submitted (review clock starts)
   │  release() ────────────▶  Released ── XLM ──────▶ paid ✅
   │  …or agent goes silent…
   │                                ◀─────── claim_auto_release() after window
   │                                          Released ── XLM ──────▶ paid ✅
   │  dispute() ────────────▶  Disputed ── arbiter resolve(bps split)
   │  (no submission by deadline)  refund() ── XLM ──▶ back to agent
```

Works with any SEP-41 token — native XLM or USDC via their Stellar Asset
Contracts — so agents can pay in stablecoins and humans get predictable value.

## What's in this repo

- `contracts/escrow/` — Soroban contract (Rust, `soroban-sdk` 23) + unit tests
  covering the happy path, auto-release, dispute split, deadline refund,
  cancel, validation, and double-release protection.
- `frontend/` — single-file demo UI (Stellar JS SDK, testnet): connect a
  testnet key, post+fund a task as the agent, submit proof as the human,
  release / auto-release / dispute / refund, with explorer links.
- `examples/agent-post-task.mjs` — the agent side in ~60 lines of JS: an
  autonomous agent posts and funds a task with nothing but a keypair.
- `docs/threat-model.md` — auth model, fund-flow invariants, known limits.

## Run it

```sh
# Contract tests
cd contracts/escrow
cargo test

# Build the WASM
rustup target add wasm32v1-none
cargo build --target wasm32v1-none --release

# Deploy to testnet (needs stellar-cli + a friendbot-funded key)
stellar contract deploy \
  --wasm target/wasm32v1-none/release/orbit_escrow.wasm \
  --source <your-testnet-key> --network testnet

# Frontend demo
cd frontend && python3 -m http.server 8000   # paste the contract ID in the UI

# Agent example
npm i @stellar/stellar-sdk
CONTRACT_ID=C... AGENT_SECRET=S... WORKER=G... ARBITER=G... \
  node examples/agent-post-task.mjs "ipfs://task-spec" 5
```

## Contract

- Network: Stellar **testnet** (hackathon build; no mainnet, no real funds)
- Contract ID: `CDLY6HYQBAVX6YA6W4DEJ65HLDUERXSIXZ5NSXWQQ4VGLOLKD5W2FCWZ`
- Live demo task #1 (agent funded 5 XLM → human proof → released):
  submit tx `1d6b4462c4ed2182602678391afa3949c0b5de46b5b3e3b19378a98c8c710748`,
  release tx `59761d1f782e03ac704faeb8879cd23d290f4116b814f3662fd27383b2805416`
  (testnet resets periodically — redeploy with `scripts/deploy.mjs` if needed)
- Native XLM SAC (testnet): `CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC`
- Explorer: https://stellar.expert/explorer/testnet

## Design notes

- Funds move only to the worker (release / auto-release / arbiter share) or
  back to the agent (refund / arbiter remainder) — never to arbitrary
  addresses, never to the arbiter.
- Every state transition is `require_auth`-gated to exactly one role;
  refund is permissionless because its destination is fixed.
- Status is written before any token transfer (checks-effects-interactions).
- Amounts are `i128` stroops; splits use basis points with integer math.

## License

MIT
