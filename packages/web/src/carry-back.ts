// Carrying what an editor here saved in a copy of another machine's file back
// to that file, never over a change made there meanwhile without asking.

import type { Copy } from "./editors.ts";
import type { Over, TextReply } from "./machine-text.ts";

/** What the user answers where the file changed on its machine too. */
export type Settled = "overwrite" | "discard" | "later";

export interface Carrying {
  /** The copy's text as it was last saved, and its version. */
  read(terminal: string): Promise<{ text: string; version: string }>;
  /** Writes `text` to the file the copy is of, on its machine. */
  write(copy: Copy, text: string, over: Over): Promise<TextReply>;
  carried(terminal: string, version: string): Promise<void>;
  discard(terminal: string): Promise<void>;
  /** Asks what to do with a copy whose file changed on its machine. */
  settle(copy: Copy): Promise<Settled>;
  failed(copy: Copy, reason: unknown): void;
}

export interface CarryBack {
  /** Carries back what is saved in `copies`, as they are told. */
  seen(copies: readonly Copy[]): void;
  /** Tries again what could not be carried, as a machine was linked. */
  again(): void;
}

export function carryBack(does: Carrying): CarryBack {
  let told: readonly Copy[] = [];
  const carrying = new Set<string>();
  // The save of each copy left as it is, until another save or another try.
  const left = new Map<string, string>();
  const carry = async (copy: Copy) => {
    const { text, version } = await does.read(copy.terminal);
    let reply = await does.write(copy, text, { is: "version", version: copy.carried });
    if (reply.op === "changed") {
      const settled = await does.settle(copy);
      if (settled === "later") return false;
      if (settled === "discard") {
        await does.discard(copy.terminal);
        return true;
      }
      reply = await does.write(copy, text, { is: "any" });
    }
    if (reply.op !== "written")
      throw new Error(reply.op === "refused" ? reply.reason : `the machine answered ${reply.op}`);
    await does.carried(copy.terminal, version);
    return true;
  };
  const look = () => {
    for (const copy of told) {
      const { terminal, saved } = copy;
      if (saved === copy.carried || carrying.has(terminal) || left.get(terminal) === saved)
        continue;
      carrying.add(terminal);
      void carry(copy)
        .catch((reason: unknown) => {
          does.failed(copy, reason);
          return false;
        })
        .then((done) => {
          carrying.delete(terminal);
          if (done) left.delete(terminal);
          else left.set(terminal, saved);
          // Saved again meanwhile, it was passed over while this was carried.
          if (told.some((one) => one.terminal === terminal && one.saved !== saved)) look();
        });
    }
  };
  return {
    seen(copies) {
      told = copies;
      look();
    },
    again() {
      left.clear();
      look();
    },
  };
}
