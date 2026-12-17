// OrbitEscrow — an AI agent posts and funds a micro-task for a human,
// entirely programmatically. This is the agent side of the marketplace:
// no platform account, no API key — just a Stellar keypair and the contract.
//
// Usage:
//   CONTRACT_ID=C... AGENT_SECRET=S... WORKER=G... ARBITER=G... \
//     node examples/agent-post-task.mjs "Label these 50 images" 5
//
// Requires: npm i @stellar/stellar-sdk   (testnet only in this demo)

import * as StellarSdk from "@stellar/stellar-sdk";

const RPC = process.env.RPC_URL ?? "https://soroban-testnet.stellar.org";
const PASSPHRASE = StellarSdk.Networks.TESTNET;
const XLM_SAC = "CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC";

const contractId = process.env.CONTRACT_ID;
const agent = StellarSdk.Keypair.fromSecret(process.env.AGENT_SECRET);
const worker = process.env.WORKER;
const arbiter = process.env.ARBITER;
const taskSpec = process.argv[2] ?? "ipfs://example-task-spec";
const amountXlm = parseFloat(process.argv[3] ?? "5");

const server = new StellarSdk.rpc.Server(RPC);
const addr = (a) => StellarSdk.Address.fromString(a).toScVal();
const u64 = (n) => StellarSdk.nativeToScVal(BigInt(n), { type: "u64" });
const i128 = (n) => StellarSdk.nativeToScVal(BigInt(n), { type: "i128" });
const str = (s) => StellarSdk.nativeToScVal(s, { type: "string" });

async function invoke(fn, args) {
  const account = await server.getAccount(agent.publicKey());
  const contract = new StellarSdk.Contract(contractId);
  let tx = new StellarSdk.TransactionBuilder(account, {
    fee: "1000000",
    networkPassphrase: PASSPHRASE,
  })
    .addOperation(contract.call(fn, ...args))
    .setTimeout(120)
    .build();
  tx = await server.prepareTransaction(tx);
  tx.sign(agent);
  const sent = await server.sendTransaction(tx);
  for (;;) {
    const got = await server.getTransaction(sent.hash);
    if (got.status === "SUCCESS")
      return got.returnValue ? StellarSdk.scValToNative(got.returnValue) : null;
    if (got.status === "FAILED") throw new Error(`${fn} failed: ${sent.hash}`);
    await new Promise((r) => setTimeout(r, 2000));
  }
}

const now = Math.floor(Date.now() / 1000);
const id = await invoke("create_task", [
  addr(agent.publicKey()),
  addr(worker),
  addr(arbiter),
  addr(XLM_SAC),
  i128(BigInt(Math.round(amountXlm * 1e7))),
  u64(now + 24 * 3600), // deadline: 24h
  u64(3600), // review window: 1h, then auto-release protects the human
  str(taskSpec),
  str(process.env.AGENT_ID ?? "did:agent:demo"),
]);
await invoke("fund", [u64(id)]);
console.log(`🤖 Agent funded task #${id}: ${amountXlm} XLM locked for ${worker}`);
console.log(`   Human submits proof, agent releases — or auto-release after 1h of silence.`);
