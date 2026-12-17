import * as StellarSdk from "@stellar/stellar-sdk";
import { readFileSync } from "fs";
const server = new StellarSdk.rpc.Server("https://soroban-testnet.stellar.org");
const kp = StellarSdk.Keypair.fromSecret(process.env.AGENT_SECRET);
async function submit(op) {
  const account = await server.getAccount(kp.publicKey());
  let tx = new StellarSdk.TransactionBuilder(account, {fee:"1000000", networkPassphrase: StellarSdk.Networks.TESTNET})
    .addOperation(op).setTimeout(120).build();
  tx = await server.prepareTransaction(tx);
  tx.sign(kp);
  const sent = await server.sendTransaction(tx);
  console.log("tx", sent.hash, sent.status);
  for (let i=0;i<40;i++){
    const got = await server.getTransaction(sent.hash);
    if (got.status==="SUCCESS") return got;
    if (got.status==="FAILED") throw new Error("failed "+sent.hash+" "+JSON.stringify(got.resultXdr?.toXDR?.("base64")??""));
    await new Promise(r=>setTimeout(r,2000));
  }
  throw new Error("timeout");
}
const wasm = readFileSync(process.env.WASM);
const up = await submit(StellarSdk.Operation.uploadContractWasm({wasm}));
const wasmHash = StellarSdk.scValToNative(up.returnValue); console.log(typeof wasmHash, wasmHash);
console.log("wasmHash", Buffer.from(wasmHash).toString("hex"));
const create = await submit(StellarSdk.Operation.createCustomContract({
  address: new StellarSdk.Address(kp.publicKey()),
  wasmHash,
  salt: StellarSdk.hash(Buffer.from("orbit-escrow-v1")),
}));
const contractId = StellarSdk.scValToNative(create.returnValue);
console.log("CONTRACT_ID", contractId);
