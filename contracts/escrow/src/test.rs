use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::{token, Address, Env, String};

use crate::{Error, EscrowStatus, OrbitEscrow, OrbitEscrowClient};

struct Setup {
    env: Env,
    client: OrbitEscrowClient<'static>,
    token: Address,
    agent: Address,
    worker: Address,
    arbiter: Address,
}

fn setup() -> Setup {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(1_000_000);

    let contract_id = env.register(OrbitEscrow, ());
    let client = OrbitEscrowClient::new(&env, &contract_id);

    // Stand-in for the native XLM / USDC Stellar Asset Contract.
    let issuer = Address::generate(&env);
    let sac = env.register_stellar_asset_contract_v2(issuer);
    let token = sac.address();

    let agent = Address::generate(&env);
    let worker = Address::generate(&env);
    let arbiter = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token).mint(&agent, &1_000_000_000);

    Setup { env, client, token, agent, worker, arbiter }
}

fn create(s: &Setup, amount: i128) -> u64 {
    s.client.create_task(
        &s.agent,
        &s.worker,
        &s.arbiter,
        &s.token,
        &amount,
        &(s.env.ledger().timestamp() + 86_400),
        &3_600,
        &String::from_str(&s.env, "ipfs://task-spec"),
        &String::from_str(&s.env, "did:agent:demo"),
    )
}

fn balance(s: &Setup, who: &Address) -> i128 {
    token::Client::new(&s.env, &s.token).balance(who)
}

#[test]
fn happy_path_agent_pays_human() {
    let s = setup();
    let id = create(&s, 100_000_000); // 10 XLM in stroops
    assert_eq!(s.client.get_task(&id).status, EscrowStatus::Created);

    s.client.fund(&id);
    assert_eq!(balance(&s, &s.agent), 900_000_000);

    s.client
        .submit_work(&id, &String::from_str(&s.env, "https://proof.example/1"));
    assert_eq!(s.client.get_task(&id).status, EscrowStatus::Submitted);

    s.client.release(&id);
    assert_eq!(balance(&s, &s.worker), 100_000_000);
    assert_eq!(s.client.get_task(&id).status, EscrowStatus::Released);
    assert_eq!(s.client.stats(&s.worker).completed_as_worker, 1);
    assert_eq!(s.client.stats(&s.agent).posted, 1);
}

#[test]
fn auto_release_when_agent_goes_silent() {
    let s = setup();
    let id = create(&s, 50_000_000);
    s.client.fund(&id);
    s.client
        .submit_work(&id, &String::from_str(&s.env, "hash:abc"));

    // Too early: review window still open.
    assert_eq!(
        s.client.try_claim_auto_release(&id),
        Err(Ok(Error::ReviewWindowOpen))
    );

    s.env.ledger().set_timestamp(s.env.ledger().timestamp() + 3_601);
    s.client.claim_auto_release(&id);
    assert_eq!(balance(&s, &s.worker), 50_000_000);
}

#[test]
fn dispute_resolved_by_arbiter_split() {
    let s = setup();
    let id = create(&s, 100_000_000);
    s.client.fund(&id);
    s.client
        .submit_work(&id, &String::from_str(&s.env, "hash:xyz"));
    s.client.dispute(&id, &s.agent);
    s.client.resolve(&id, &7_000); // 70% worker / 30% agent

    assert_eq!(balance(&s, &s.worker), 70_000_000);
    assert_eq!(balance(&s, &s.agent), 930_000_000);
    assert_eq!(s.client.stats(&s.worker).disputed, 1);
}

#[test]
fn refund_after_deadline_without_submission() {
    let s = setup();
    let id = create(&s, 40_000_000);
    s.client.fund(&id);

    assert_eq!(
        s.client.try_refund(&id),
        Err(Ok(Error::DeadlineNotReached))
    );

    s.env.ledger().set_timestamp(s.env.ledger().timestamp() + 86_401);
    s.client.refund(&id);
    assert_eq!(balance(&s, &s.agent), 1_000_000_000);
    assert_eq!(balance(&s, &s.worker), 0);
}

#[test]
fn cancel_only_before_funding() {
    let s = setup();
    let id = create(&s, 10_000_000);
    s.client.cancel(&id);
    assert_eq!(s.client.get_task(&id).status, EscrowStatus::Cancelled);
    assert_eq!(s.client.try_fund(&id), Err(Ok(Error::WrongStatus)));
}

#[test]
fn validation_rejects_bad_tasks() {
    let s = setup();
    let deadline = s.env.ledger().timestamp() + 86_400;
    let uri = String::from_str(&s.env, "ipfs://t");
    let aid = String::from_str(&s.env, "");

    // Zero amount.
    assert_eq!(
        s.client.try_create_task(
            &s.agent, &s.worker, &s.arbiter, &s.token, &0, &deadline, &60, &uri, &aid
        ),
        Err(Ok(Error::InvalidAmount))
    );
    // Agent == worker.
    assert_eq!(
        s.client.try_create_task(
            &s.agent, &s.agent, &s.arbiter, &s.token, &1, &deadline, &60, &uri, &aid
        ),
        Err(Ok(Error::PartiesMustDiffer))
    );
    // Past deadline.
    assert_eq!(
        s.client.try_create_task(
            &s.agent, &s.worker, &s.arbiter, &s.token, &1, &1, &60, &uri, &aid
        ),
        Err(Ok(Error::InvalidDeadline))
    );
    // Unknown id.
    assert!(matches!(s.client.try_get_task(&999), Err(Ok(Error::NotFound))));
}

#[test]
fn double_release_impossible() {
    let s = setup();
    let id = create(&s, 10_000_000);
    s.client.fund(&id);
    s.client
        .submit_work(&id, &String::from_str(&s.env, "hash:1"));
    s.client.release(&id);
    assert_eq!(s.client.try_release(&id), Err(Ok(Error::WrongStatus)));
    assert_eq!(
        s.client.try_claim_auto_release(&id),
        Err(Ok(Error::WrongStatus))
    );
    assert_eq!(balance(&s, &s.worker), 10_000_000);
}
