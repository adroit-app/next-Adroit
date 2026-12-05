// Adroit Link in the browser, with types: pairing with a machine, linking to
// it over WebSocket, and its streams. The link runs in WebAssembly built from
// crates/link-web (`just wasm`); call `init` or `initSync` once first.

import {
  connect as connectRaw,
  fingerprintOf,
  generateCode,
  generateSecret,
  default as init,
  initSync,
  pair as pairRaw,
  type Link as RawLink,
  type Stream as RawStream,
} from "../wasm/adroit_link_web.js";

export { fingerprintOf, generateCode, generateSecret, init, initSync };

/**
 * Asks the machine at `url` to pair with the key whose secret is `secret`,
 * under `name`, with the `code` the page shows its user to type on the
 * machine. Resolves with the machine's fingerprint.
 */
export async function pair(
  url: string,
  secret: Uint8Array,
  name: string,
  code: string,
): Promise<string> {
  return (await pairRaw(url, secret, name, code)) as string;
}

/** Links to the machine at `url` whose fingerprint is `server`. */
export async function connect(url: string, secret: Uint8Array, server: string): Promise<Link> {
  return new Link((await connectRaw(url, secret, server)) as RawLink);
}

export class Link {
  readonly #raw: RawLink;

  constructor(raw: RawLink) {
    this.#raw = raw;
  }

  open(name: string): Stream {
    return new Stream(this.#raw.open(name));
  }

  /** Resolves with why the link closed, once it has. */
  async closed(): Promise<string> {
    return (await this.#raw.closed()) as string;
  }

  /**
   * Sends `request` as JSON on a new stream `name` and resolves with the one
   * answer, as the `sessions` and `pairing` streams take requests.
   */
  async ask<Reply>(name: string, request: unknown): Promise<Reply> {
    const stream = this.open(name);
    await stream.sendJson(request);
    const reply = await stream.recvJson<Reply>();
    if (reply === undefined) {
      throw new Error(`the ${name} stream ended with no answer`);
    }
    return reply;
  }
}

export class Stream {
  readonly #raw: RawStream;

  constructor(raw: RawStream) {
    this.#raw = raw;
  }

  async send(message: Uint8Array): Promise<void> {
    await this.#raw.send(message);
  }

  /** The next message, or `undefined` once the other side ended the stream. */
  async recv(): Promise<Uint8Array | undefined> {
    return (await this.#raw.recv()) as Uint8Array | undefined;
  }

  async sendJson(message: unknown): Promise<void> {
    await this.send(new TextEncoder().encode(JSON.stringify(message)));
  }

  async recvJson<Message>(): Promise<Message | undefined> {
    const message = await this.recv();
    return message === undefined
      ? undefined
      : (JSON.parse(new TextDecoder().decode(message)) as Message);
  }

  finish(): void {
    this.#raw.finish();
  }

  reset(reason: string): void {
    this.#raw.reset(reason);
  }
}
