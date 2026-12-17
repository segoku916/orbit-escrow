import * as StellarSdk from "@stellar/stellar-sdk";
const server = new StellarSdk.rpc.Server("https://soroban-testnet.stellar.org");
const contractId = process.env.CONTRACT_ID;
async function invoke(secret, fn, args) {
  const kp = StellarSdk.Keypair.fromSecret(secret);
  const account = await server.getAccount(kp.publicKey());
  let tx = new StellarSdk.TransactionBuilder(account, {fee:"1000000", networkPassphrase: StellarSdk.Networks.TESTNET})
    .addOperation(new StellarSdk.Contract(contractId).call(fn, ...args)).setTimeout(120).build();
  tx = await server.prepareTransaction(tx); tx.sign(kp);
  const sent = await server.sendTransaction(tx);
  for (;;) { const got = await server.getTransaction(sent.hash);
    if (got.status==="SUCCESS") { console.log(fn, "✅", sent.hash); return got.returnValue ? StellarSdk.scValToNative(got.returnValue) : null; }
    if (got.status==="FAILED") throw new Error(fn+" failed "+sent.hash);
    await new Promise(r=>setTimeout(r,2000)); }
}
const u64=n=>StellarSdk.nativeToScVal(BigInt(n),{type:"u64"});
const str=s=>StellarSdk.nativeToScVal(s,{type:"string"});
await invoke(process.env.WORKER_SECRET,"submit_work",[u64(1),str("https://proof.example/demo-deliverable")]);
await invoke(process.env.AGENT_SECRET,"release",[u64(1)]);
const task = await invoke(process.env.AGENT_SECRET,"get_task",[u64(1)]);
console.log(JSON.stringify(task,(k,v)=>typeof v==="bigint"?v.toString():v,2));
