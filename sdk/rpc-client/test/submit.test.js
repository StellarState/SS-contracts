import assert from "node:assert/strict";
import test from "node:test";
import { Keypair } from "@stellar/stellar-sdk";
import { Account } from "@stellar/stellar-sdk";
import { InvoiceEscrowRpcClient } from "../dist/index.js";

const CONTRACT = "CAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAHK3M";
const noSleep = async () => {};

/** A client whose RPC server is a scripted fake. */
function clientWith({ sends = [], gets = [] }) {
  const client = new InvoiceEscrowRpcClient({ contractId: CONTRACT, rpcUrl: "http://localhost:8000/rpc" });
  const calls = { send: 0, get: 0, hashes: [] };
  client.server = {
    getAccount: async (publicKey) => new Account(publicKey, "1"),
    prepareTransaction: async (tx) => tx,
    sendTransaction: async () => sends[Math.min(calls.send++, sends.length - 1)],
    getTransaction: async (hash) => {
      calls.hashes.push(hash);
      return gets[Math.min(calls.get++, gets.length - 1)];
    },
  };
  return { client, calls };
}

const options = { sleep: noSleep, pollAttempts: 3, maxSendAttempts: 3 };

test("returns hash, ledger and return value on success", async () => {
  const { client, calls } = clientWith({
    sends: [{ status: "PENDING", hash: "ignored" }],
    gets: [{ status: "NOT_FOUND" }, { status: "SUCCESS", ledger: 42, returnValue: undefined }],
  });
  const result = await client.submitTransaction("get_config", [], Keypair.random(), options);
  assert.equal(result.status, "confirmed");
  assert.equal(result.ledger, 42);
  assert.match(result.hash, /^[0-9a-f]{64}$/);
  assert.equal(result.sendAttempts, 1);
  assert.equal(calls.get, 2);
});

test("surfaces an included failure with diagnostics", async () => {
  const { client } = clientWith({
    sends: [{ status: "PENDING", hash: "x" }],
    gets: [{ status: "FAILED", ledger: 7, resultXdr: { toXDR: () => "RESULT" } }],
  });
  const result = await client.submitTransaction("get_config", [], Keypair.random(), options);
  assert.equal(result.status, "failed");
  assert.equal(result.diagnostics, "RESULT");
});

test("retries temporary rejection a bounded number of times without reporting success", async () => {
  const { client, calls } = clientWith({ sends: [{ status: "TRY_AGAIN_LATER", hash: "x" }], gets: [] });
  const result = await client.submitTransaction("get_config", [], Keypair.random(), options);
  assert.equal(result.status, "rejected");
  assert.equal(result.sendAttempts, 3);
  assert.equal(calls.send, 3);
  assert.equal(calls.get, 0);
});

test("a retry can be accepted after a temporary rejection", async () => {
  const { client } = clientWith({
    sends: [{ status: "TRY_AGAIN_LATER", hash: "x" }, { status: "PENDING", hash: "x" }],
    gets: [{ status: "SUCCESS", ledger: 9 }],
  });
  const result = await client.submitTransaction("get_config", [], Keypair.random(), options);
  assert.equal(result.status, "confirmed");
  assert.equal(result.sendAttempts, 2);
});

test("terminal rejection is explicit and is not retried", async () => {
  const { client, calls } = clientWith({
    sends: [{ status: "ERROR", hash: "x", errorResult: { toXDR: () => "BAD" } }],
    gets: [],
  });
  const result = await client.submitTransaction("get_config", [], Keypair.random(), options);
  assert.equal(result.status, "rejected");
  assert.equal(result.diagnostics, "BAD");
  assert.equal(calls.send, 1);
});

test("polling expiry returns unresolved with the original hash", async () => {
  const { client, calls } = clientWith({
    sends: [{ status: "PENDING", hash: "x" }],
    gets: [{ status: "NOT_FOUND" }],
  });
  const result = await client.submitTransaction("get_config", [], Keypair.random(), options);
  assert.equal(result.status, "unresolved");
  assert.equal(calls.get, 3);
  assert.deepEqual(new Set(calls.hashes), new Set([result.hash]));
});

test("recovery queries a known hash before any replacement is built", async () => {
  const { client, calls } = clientWith({ gets: [{ status: "SUCCESS", ledger: 11 }] });
  const result = await client.getTransactionOutcome("abc123", options);
  assert.equal(result.status, "confirmed");
  assert.equal(result.hash, "abc123");
  assert.equal(calls.send, 0);
  assert.deepEqual(calls.hashes, ["abc123"]);
});

test("an already known transaction is treated as accepted and polled", async () => {
  const { client } = clientWith({
    sends: [{ status: "DUPLICATE", hash: "x" }],
    gets: [{ status: "SUCCESS", ledger: 5 }],
  });
  const result = await client.submitTransaction("get_config", [], Keypair.random(), options);
  assert.equal(result.status, "confirmed");
});
