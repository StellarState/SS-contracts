import {
  Account,
  Contract,
  Keypair,
  Networks,
  Operation,
  rpc,
  TransactionBuilder,
  xdr,
} from "@stellar/stellar-sdk";

export interface RpcClientOptions {
  contractId: string;
  rpcUrl: string;
  networkPassphrase?: string;
  timeoutMs?: number;
}

/** Terminal or pending outcome of a submission. */
export type SubmitStatus = "confirmed" | "failed" | "rejected" | "unresolved";

export interface SubmitOptions {
  /** Times a temporarily rejected (TRY_AGAIN_LATER) transaction is sent. Default 3. */
  maxSendAttempts?: number;
  /** Delay between send attempts in milliseconds. Default 500. */
  retryDelayMs?: number;
  /** Times the transaction hash is queried before giving up. Default 20. */
  pollAttempts?: number;
  /** Delay between polls in milliseconds. Default 1000. */
  pollIntervalMs?: number;
  /** Replaceable delay, mainly for tests. */
  sleep?: (ms: number) => Promise<void>;
}

/**
 * Result of a submission. `hash` is always the hash of the signed transaction so
 * a caller can recover with `getTransactionOutcome(hash)` instead of resubmitting.
 */
export interface SubmitResult {
  status: SubmitStatus;
  hash: string;
  ledger?: number;
  returnValue?: xdr.ScVal;
  /** Base64 result XDR or the server's error description for failures. */
  diagnostics?: string;
  /** Number of times the transaction was sent. */
  sendAttempts: number;
}

const defaultSleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

/** Small convenience wrapper for read and write calls to InvoiceEscrow. */
export class InvoiceEscrowRpcClient {
  readonly server: rpc.Server;
  readonly contractId: string;
  readonly networkPassphrase: string;

  constructor(options: RpcClientOptions) {
    this.contractId = options.contractId;
    this.networkPassphrase = options.networkPassphrase ?? Networks.TESTNET;
    this.server = new rpc.Server(options.rpcUrl, {
      allowHttp: options.rpcUrl.startsWith("http://"),
      timeout: options.timeoutMs,
    });
  }

  async query<T>(method: string, args: Record<string, unknown> = {}): Promise<T> {
    const { result } = await this.server.queryContract<T>(
      this.contractId,
      method,
      args,
      this.networkPassphrase,
    );
    return result;
  }

  getEscrow<T = unknown>(invoiceId: string): Promise<T> {
    return this.query<T>("get_escrow", { invoice_id: invoiceId });
  }

  getEscrowStatus<T = unknown>(invoiceId: string): Promise<T> {
    return this.query<T>("get_escrow_status", { invoice_id: invoiceId });
  }

  getConfig<T = unknown>(): Promise<T> {
    return this.query<T>("get_config");
  }

  /** Submit a contract method using its already encoded Soroban arguments. */
  async submit(method: string, args: xdr.ScVal[], signer: Keypair): Promise<rpc.Api.GetTransactionResponse> {
    const account: Account = await this.server.getAccount(signer.publicKey());
    const call = new Contract(this.contractId).call(method, ...args);
    const tx = new TransactionBuilder(account, {
      fee: "100",
      networkPassphrase: this.networkPassphrase,
    })
      .addOperation(call)
      .setTimeout(30)
      .build();
    const prepared = await this.server.prepareTransaction(tx);
    prepared.sign(signer);
    const sent = await this.server.sendTransaction(prepared);
    if (sent.status === "ERROR") {
      throw new Error(`RPC rejected transaction ${sent.hash}`);
    }
    return this.server.pollTransaction(sent.hash);
  }

  /**
   * Submit a contract method and report an explicit outcome:
   * - `confirmed`: included and successful (hash, ledger, return value).
   * - `failed`: included but failed (diagnostics carry the result XDR).
   * - `rejected`: not accepted after bounded retries, or rejected as invalid.
   * - `unresolved`: accepted but not seen within the polling budget. The original
   *   hash is kept; query it with `getTransactionOutcome` before building a
   *   replacement so another account sequence is not consumed blindly.
   * The same signed transaction is re-sent on temporary rejection, so retries
   * cannot double-spend a sequence number.
   */
  async submitTransaction(
    method: string,
    args: xdr.ScVal[],
    signer: Keypair,
    options: SubmitOptions = {},
  ): Promise<SubmitResult> {
    const maxSendAttempts = options.maxSendAttempts ?? 3;
    const retryDelayMs = options.retryDelayMs ?? 500;
    const sleep = options.sleep ?? defaultSleep;

    const account: Account = await this.server.getAccount(signer.publicKey());
    const call = new Contract(this.contractId).call(method, ...args);
    const tx = new TransactionBuilder(account, {
      fee: "100",
      networkPassphrase: this.networkPassphrase,
    })
      .addOperation(call)
      .setTimeout(30)
      .build();
    const prepared = await this.server.prepareTransaction(tx);
    prepared.sign(signer);
    const hash = prepared.hash().toString("hex");

    let sendAttempts = 0;
    while (sendAttempts < maxSendAttempts) {
      sendAttempts += 1;
      const sent = await this.server.sendTransaction(prepared);
      const status = String(sent.status);
      if (status === "PENDING" || status === "DUPLICATE") {
        return { ...(await this.pollOutcome(hash, options)), sendAttempts };
      }
      if (status === "TRY_AGAIN_LATER") {
        if (sendAttempts < maxSendAttempts) {
          await sleep(retryDelayMs);
          continue;
        }
        return { status: "rejected", hash, diagnostics: "TRY_AGAIN_LATER", sendAttempts };
      }
      return { status: "rejected", hash, diagnostics: this.describeSendError(sent), sendAttempts };
    }
    return { status: "rejected", hash, diagnostics: "no send attempts allowed", sendAttempts };
  }

  /** Look up a known hash, polling within the configured budget. */
  async getTransactionOutcome(hash: string, options: SubmitOptions = {}): Promise<SubmitResult> {
    return { ...(await this.pollOutcome(hash, options)), sendAttempts: 0 };
  }

  private describeSendError(sent: rpc.Api.SendTransactionResponse): string {
    const result = sent.errorResult;
    return result ? result.toXDR("base64") : `RPC rejected transaction ${sent.hash}`;
  }

  private async pollOutcome(
    hash: string,
    options: SubmitOptions,
  ): Promise<Omit<SubmitResult, "sendAttempts">> {
    const pollAttempts = options.pollAttempts ?? 20;
    const pollIntervalMs = options.pollIntervalMs ?? 1000;
    const sleep = options.sleep ?? defaultSleep;
    for (let attempt = 0; attempt < pollAttempts; attempt += 1) {
      const response = await this.server.getTransaction(hash);
      const status = String(response.status);
      if (status === "SUCCESS") {
        const ok = response as rpc.Api.GetSuccessfulTransactionResponse;
        return { status: "confirmed", hash, ledger: ok.ledger, returnValue: ok.returnValue };
      }
      if (status === "FAILED") {
        const failed = response as rpc.Api.GetFailedTransactionResponse;
        return {
          status: "failed",
          hash,
          ledger: failed.ledger,
          diagnostics: failed.resultXdr ? failed.resultXdr.toXDR("base64") : "transaction failed",
        };
      }
      if (attempt < pollAttempts - 1) {
        await sleep(pollIntervalMs);
      }
    }
    return { status: "unresolved", hash };
  }

  /** Exposes a prepared Operation for clients that need custom transaction composition. */
  contractCall(method: string, ...args: xdr.ScVal[]): Operation {
    return new Contract(this.contractId).call(method, ...args);
  }
}
