/** Owner id of notes on an idle worktree (R-5): "wt-" and the FNV-1a 64 hash of its path, as src/notes.rs. */
export function idleId(path: string): string {
  let h = 0xcbf29ce484222325n;
  for (const b of new TextEncoder().encode(path)) {
    h ^= BigInt(b);
    h = (h * 0x100000001b3n) & 0xffffffffffffffffn;
  }
  return `wt-${h.toString(16).padStart(16, "0")}`;
}

export function notesOwner(owner: string | null, path: string): string {
  return owner ?? idleId(path);
}
