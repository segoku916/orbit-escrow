#![no_std]
//! OrbitEscrow — trustless escrow for AI-agent ↔ human micro-tasks on Stellar.
//!
//! An AI agent (or any programmatic client) locks XLM/USDC in this Soroban
//! contract for a micro-task. A human worker accepts by submitting proof of
//! work on-chain. The agent releases payment, or either side disputes and an
//! arbiter splits the funds. Two agent-specific safeguards:
//!
//! * **Auto-release:** if the agent goes offline / never reviews, the worker
//!   can claim payment once the review window after submission elapses.
//! * **Deadline refund:** if no work is submitted by the deadline, the agent
//!   is refunded in full — no human needs to babysit the escrow.
//!
//! Every task carries an `agent_id` (e.g. a DID / handle) and a `task_uri`
//! pointing at the machine-readable task spec, so agent frameworks can
//! discover, fund and settle tasks without a platform in the middle.
//! Completed/disputed counters per address give agents and humans a portable
//! on-chain reputation signal.

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, token, Address, Env,
    String,
};

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    NotFound = 1,
    InvalidAmount = 2,
    InvalidDeadline = 3,
    InvalidReviewWindow = 4,
    PartiesMustDiffer = 5,
    WrongStatus = 6,
    NotAgent = 7,
    NotWorker = 8,
    NotArbiter = 9,
    NotParty = 10,
    DeadlineNotReached = 11,
    ReviewWindowOpen = 12,
    InvalidBps = 13,
    EmptyProof = 14,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EscrowStatus {
    Created,   // waiting for funding
    Funded,    // locked, worker can submit
    Submitted, // proof submitted, agent review window running
    Released,  // paid to worker (terminal)
    Disputed,  // arbiter decision pending
    Resolved,  // arbiter split applied (terminal)
    Refunded,  // deadline passed without submission (terminal)
    Cancelled, // cancelled before funding (terminal)
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct Escrow {
    /// Task poster — typically an AI agent's wallet, any Stellar address works.
    pub agent: Address,
    /// Human (or agent) worker who delivers the task.
    pub worker: Address,
    pub arbiter: Address,
    /// SEP-41 token contract (native XLM SAC or USDC SAC on Stellar).
    pub token: Address,
    pub amount: i128,
    /// Ledger timestamp after which an unsubmitted task can be refunded.
    pub deadline: u64,
    /// Seconds the agent has to review a submission before auto-release.
    pub review_window: u64,
    pub submitted_at: u64,
    pub status: EscrowStatus,
    /// Machine-readable task spec (URL / IPFS CID / hash).
    pub task_uri: String,
    /// Agent identity string (DID, handle, framework id). May be empty.
    pub agent_id: String,
    /// Work proof (hash / URL), empty until submitted.
    pub proof: String,
}

/// Portable reputation counters, updated on terminal transitions.
#[contracttype]
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub posted: u64,
    pub completed_as_worker: u64,
    pub disputed: u64,
}

#[contracttype]
enum DataKey {
    Counter,
    Escrow(u64),
    Stats(Address),
}

const MAX_REVIEW_WINDOW: u64 = 30 * 24 * 60 * 60; // 30 days
const TTL_THRESHOLD: u32 = 100_000;
const TTL_EXTEND: u32 = 500_000;

fn load(env: &Env, id: u64) -> Result<Escrow, Error> {
    env.storage()
        .persistent()
        .get(&DataKey::Escrow(id))
        .ok_or(Error::NotFound)
}

fn save(env: &Env, id: u64, escrow: &Escrow) {
    let key = DataKey::Escrow(id);
    env.storage().persistent().set(&key, escrow);
    env.storage()
        .persistent()
        .extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND);
}

fn bump_stats(env: &Env, who: &Address, f: impl Fn(&mut Stats)) {
    let key = DataKey::Stats(who.clone());
    let mut stats: Stats = env.storage().persistent().get(&key).unwrap_or_default();
    f(&mut stats);
    env.storage().persistent().set(&key, &stats);
    env.storage()
        .persistent()
        .extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND);
}

fn pay(env: &Env, escrow: &Escrow, to: &Address, amount: i128) {
    if amount > 0 {
        token::Client::new(env, &escrow.token).transfer(
            &env.current_contract_address(),
            to,
            &amount,
        );
    }
}

#[contract]
pub struct OrbitEscrow;

#[contractimpl]
impl OrbitEscrow {
    /// Create a micro-task escrow. Caller is the agent; funding is separate
    /// so an agent can pre-announce a task before locking funds.
    #[allow(clippy::too_many_arguments)]
    pub fn create_task(
        env: Env,
        agent: Address,
        worker: Address,
        arbiter: Address,
        token: Address,
        amount: i128,
        deadline: u64,
        review_window: u64,
        task_uri: String,
        agent_id: String,
    ) -> Result<u64, Error> {
        agent.require_auth();
        if amount <= 0 {
            return Err(Error::InvalidAmount);
        }
        if deadline <= env.ledger().timestamp() {
            return Err(Error::InvalidDeadline);
        }
        if review_window == 0 || review_window > MAX_REVIEW_WINDOW {
            return Err(Error::InvalidReviewWindow);
        }
        if agent == worker || agent == arbiter || worker == arbiter {
            return Err(Error::PartiesMustDiffer);
        }

        let id: u64 = env
            .storage()
            .instance()
            .get(&DataKey::Counter)
            .unwrap_or(0)
            + 1;
        env.storage().instance().set(&DataKey::Counter, &id);
        env.storage()
            .instance()
            .extend_ttl(TTL_THRESHOLD, TTL_EXTEND);

        let escrow = Escrow {
            agent: agent.clone(),
            worker,
            arbiter,
            token,
            amount,
            deadline,
            review_window,
            submitted_at: 0,
            status: EscrowStatus::Created,
            task_uri,
            agent_id,
            proof: String::from_str(&env, ""),
        };
        save(&env, id, &escrow);
        bump_stats(&env, &agent, |s| s.posted += 1);
        env.events()
            .publish((symbol_short!("created"), id), amount);
        Ok(id)
    }

    /// Agent locks the full amount in the contract.
    pub fn fund(env: Env, id: u64) -> Result<(), Error> {
        let mut escrow = load(&env, id)?;
        escrow.agent.require_auth();
        if escrow.status != EscrowStatus::Created {
            return Err(Error::WrongStatus);
        }
        token::Client::new(&env, &escrow.token).transfer(
            &escrow.agent,
            &env.current_contract_address(),
            &escrow.amount,
        );
        escrow.status = EscrowStatus::Funded;
        save(&env, id, &escrow);
        env.events()
            .publish((symbol_short!("funded"), id), escrow.amount);
        Ok(())
    }

    /// Worker submits proof of work; starts the agent review window.
    pub fn submit_work(env: Env, id: u64, proof: String) -> Result<(), Error> {
        let mut escrow = load(&env, id)?;
        escrow.worker.require_auth();
        if escrow.status != EscrowStatus::Funded {
            return Err(Error::WrongStatus);
        }
        if proof.is_empty() {
            return Err(Error::EmptyProof);
        }
        escrow.proof = proof;
        escrow.submitted_at = env.ledger().timestamp();
        escrow.status = EscrowStatus::Submitted;
        save(&env, id, &escrow);
        env.events().publish((symbol_short!("submit"), id), ());
        Ok(())
    }

    /// Agent approves the work and pays the worker in full.
    pub fn release(env: Env, id: u64) -> Result<(), Error> {
        let mut escrow = load(&env, id)?;
        escrow.agent.require_auth();
        if escrow.status != EscrowStatus::Submitted {
            return Err(Error::WrongStatus);
        }
        escrow.status = EscrowStatus::Released;
        save(&env, id, &escrow);
        pay(&env, &escrow, &escrow.worker.clone(), escrow.amount);
        bump_stats(&env, &escrow.worker.clone(), |s| {
            s.completed_as_worker += 1
        });
        env.events()
            .publish((symbol_short!("released"), id), escrow.amount);
        Ok(())
    }

    /// Auto-release: agent never reviewed within the review window, so the
    /// worker claims payment directly. This is the "agent went offline"
    /// safeguard that makes agent-posted tasks safe for humans to accept.
    pub fn claim_auto_release(env: Env, id: u64) -> Result<(), Error> {
        let mut escrow = load(&env, id)?;
        escrow.worker.require_auth();
        if escrow.status != EscrowStatus::Submitted {
            return Err(Error::WrongStatus);
        }
        if env.ledger().timestamp() < escrow.submitted_at + escrow.review_window {
            return Err(Error::ReviewWindowOpen);
        }
        escrow.status = EscrowStatus::Released;
        save(&env, id, &escrow);
        pay(&env, &escrow, &escrow.worker.clone(), escrow.amount);
        bump_stats(&env, &escrow.worker.clone(), |s| {
            s.completed_as_worker += 1
        });
        env.events()
            .publish((symbol_short!("autorele"), id), escrow.amount);
        Ok(())
    }

    /// Either party opens a dispute after submission.
    pub fn dispute(env: Env, id: u64, caller: Address) -> Result<(), Error> {
        let mut escrow = load(&env, id)?;
        caller.require_auth();
        if caller != escrow.agent && caller != escrow.worker {
            return Err(Error::NotParty);
        }
        if escrow.status != EscrowStatus::Submitted {
            return Err(Error::WrongStatus);
        }
        escrow.status = EscrowStatus::Disputed;
        save(&env, id, &escrow);
        bump_stats(&env, &escrow.agent.clone(), |s| s.disputed += 1);
        bump_stats(&env, &escrow.worker.clone(), |s| s.disputed += 1);
        env.events().publish((symbol_short!("disputed"), id), ());
        Ok(())
    }

    /// Arbiter splits the locked funds; `worker_bps` is basis points
    /// (0..=10_000) paid to the worker, the remainder refunds the agent.
    pub fn resolve(env: Env, id: u64, worker_bps: u32) -> Result<(), Error> {
        let mut escrow = load(&env, id)?;
        escrow.arbiter.require_auth();
        if escrow.status != EscrowStatus::Disputed {
            return Err(Error::WrongStatus);
        }
        if worker_bps > 10_000 {
            return Err(Error::InvalidBps);
        }
        let worker_amount = escrow.amount * worker_bps as i128 / 10_000;
        let agent_amount = escrow.amount - worker_amount;
        escrow.status = EscrowStatus::Resolved;
        save(&env, id, &escrow);
        pay(&env, &escrow, &escrow.worker.clone(), worker_amount);
        pay(&env, &escrow, &escrow.agent.clone(), agent_amount);
        if worker_amount > 0 {
            bump_stats(&env, &escrow.worker.clone(), |s| {
                s.completed_as_worker += 1
            });
        }
        env.events()
            .publish((symbol_short!("resolved"), id), worker_amount);
        Ok(())
    }

    /// Deadline passed with no submission: full refund to the agent.
    /// Callable by anyone — funds can only ever go back to the agent.
    pub fn refund(env: Env, id: u64) -> Result<(), Error> {
        let mut escrow = load(&env, id)?;
        if escrow.status != EscrowStatus::Funded {
            return Err(Error::WrongStatus);
        }
        if env.ledger().timestamp() < escrow.deadline {
            return Err(Error::DeadlineNotReached);
        }
        escrow.status = EscrowStatus::Refunded;
        save(&env, id, &escrow);
        pay(&env, &escrow, &escrow.agent.clone(), escrow.amount);
        env.events()
            .publish((symbol_short!("refunded"), id), escrow.amount);
        Ok(())
    }

    /// Agent cancels before funding. No funds are locked yet.
    pub fn cancel(env: Env, id: u64) -> Result<(), Error> {
        let mut escrow = load(&env, id)?;
        escrow.agent.require_auth();
        if escrow.status != EscrowStatus::Created {
            return Err(Error::WrongStatus);
        }
        escrow.status = EscrowStatus::Cancelled;
        save(&env, id, &escrow);
        env.events().publish((symbol_short!("cancelled"), id), ());
        Ok(())
    }

    pub fn get_task(env: Env, id: u64) -> Result<Escrow, Error> {
        load(&env, id)
    }

    pub fn task_count(env: Env) -> u64 {
        env.storage()
            .instance()
            .get(&DataKey::Counter)
            .unwrap_or(0)
    }

    pub fn stats(env: Env, who: Address) -> Stats {
        env.storage()
            .persistent()
            .get(&DataKey::Stats(who))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod test;
