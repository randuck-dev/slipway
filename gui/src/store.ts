// The state of the window and everything that changes it: connection, snapshot, cursor, modes, overlays and the actions
// behind every key of the key map. Components only read it (useSyncExternalStore) and call its methods.
import { editKey, FILTERS, parseLine, SORTS, startCmdState, type CmdCtx, type CmdState, type Prefix } from "./cmdline";
import { cleanTitle, dur, isPermissionPrompt, KIND_WORD, PR_SHORT, summarize } from "./format";
import { fuzzyScore } from "./fuzzy";
import { loadSeen, saveSeen, SEEN_AFTER_MS, seenKey, type SeenMap } from "./seen";
import { notifyOs, setBadge } from "./notify";
import { fresh, feed, tokenOf, whichKey, type Def, type Pending, type Which, type Zone } from "./keymap";
import {
  buildList, countLanes, isLandedRow, locate, nextIndex, nextPrTarget, ovRows, rowText, rowWorktree, splitCandidates, type LRow, type ListData, type OvFilter, type OvRow,
  type OvSortKey, type SessionVM, OV_FILTERS, OV_FIRST_DIR, OV_SORTS, type SortMode,
} from "./list";
import { loadMarks, marksOf, renameMarks, saveMarks, setMark, validMark, type Marks } from "./marks";
import { notesOwner } from "./notes";
import { applyTheme, AUTO, loadPref, parsePref, resolveTheme, savePref, systemDark, THEME_NAMES, THEMES } from "./palettes";
import {
  SlipwayClient, textToBase64, type CleanupPlan, type Note, type Review, type Session, type Snapshot, type Worktree,
} from "./protocol";
import { editorLine, firstChange, flatLines, noteLine, rangeOf, startLine, stepChange } from "./reviewlines";
import { loadSettings, openTransport, openUrl, saveSettings, type Settings } from "./transport";

export type Mode = "NORMAL" | "INSERT" | "COMMAND" | "SEARCH" | "FIND" | "PICK" | "HELP" | "CLEAN" | "CONFIRM" | "SETTINGS";

export type Overlay =
  | { kind: "find"; q: string; i: number }
  | { kind: "theme"; i: number; orig: string }
  | { kind: "help" }
  | { kind: "clean"; plan: CleanupPlan; session: string | null; sel: boolean[]; close: boolean; i: number; owners?: CleanOwner[] }
  | { kind: "pick"; title: string; items: { label: string; hint?: string }[]; i: number; onPick: (i: number) => void }
  | { kind: "confirm"; text: string; yes: string; onYes: () => void }
  | { kind: "settings" };

/** Bulk clean-up (:clean landed): who owns each plan item, so each owner's items are run together. */
export interface CleanOwner { session: string | null; canClose: boolean }

export interface ReviewState {
  worktree: string;
  owner: string;
  name: string;
  sid: string | null;
  fi: number;
  li: number;
  /** Visual selection (V): the line it started on. */
  anchor: number | null;
  zprev: Zone;
  data: Review | null;
  error: string | null;
  notes: Note[];
}

export interface Toast { title: string; body: string }
export interface Conn { status: "connecting" | "online" | "offline"; error?: string }
export interface FindItem { g: string; icon: string; label: string; hint: string; run: () => void; /** ⇧⏎ */ alt?: () => void; sw?: string[] }

const clamp = (v: number, a: number, b: number) => Math.max(a, Math.min(b, v));
const nowS = () => Math.floor(Date.now() / 1000);
const KEYS = { yes: "1", no: "\x1b" };

export interface UI {
  zone: Zone;
  mode: Mode;
  /** Key of the row under the cursor. */
  cur: string | null;
  curParent: string | null;
  curIndex: number;
  /** The session shown in the main pane. */
  sel: string | null;
  tabs: string[];
  split: null | "v" | "s";
  split2: string | null;
  gfold: Record<string, boolean>;
  group: "attention" | "repo";
  lsort: SortMode;
  marks: Marks;
  prev: string | null;
  msg: { t: string; k: "" | "ok" | "err" } | null;
  last: { def: Def; n: number | null; a: string } | null;
  ov: Overlay | null;
  cmd: CmdState | null;
  search: { q: string; origin: string | number | null };
  icur: number;
  review: ReviewState | null;
  osort: [OvSortKey, 1 | -1];
  ofilter: OvFilter;
  ocur: number;
  inspOn: boolean;
  /** The review's session terminal beside the diff (⌃w v in a review). */
  rvterm: boolean;
  view: "focus" | "overview";
  hist: string[];
  themePref: string;
  fit: boolean;
  pend: Pending;
  wk: Which | null;
  toast: Toast | null;
  /** The `g` of a pending `⌃\` in INSERT mode. */
  insEsc: boolean;
}

export class Controller {
  st: UI;
  snap: Snapshot | null = null;
  client: SlipwayClient | null = null;
  conn: Conn = { status: "connecting" };
  settings: Settings = loadSettings();
  now = nowS();
  notesTick = 0;
  notes: Record<string, Note[]> = {};
  dismissed = new Set<string>();
  version = 0;

  private listeners = new Set<() => void>();
  private gen = 0;
  private fetching = { busy: false, dirty: false };
  private foldOver: Record<string, boolean> = {};
  private extras: Session[] = [];
  private undo: { label: string; f: () => Promise<void> }[] = [];
  private msgTimer: ReturnType<typeof setTimeout> | undefined;
  private toastTimer: ReturnType<typeof setTimeout> | undefined;
  private wkTimer: ReturnType<typeof setTimeout> | undefined;
  private tickTimer: ReturnType<typeof setInterval> | undefined;
  private lastStates = new Map<string, string>();
  /** Finished sessions already looked at, persisted (seen.ts). */
  private seenMap: SeenMap = loadSeen(nowS());
  private seenSet = new Set(Object.keys(this.seenMap));
  private seenTimer: ReturnType<typeof setTimeout> | undefined;
  private seenWatch: string | null = null;
  private badge = -1;
  /** The repo a "new worktree in <repo>" entry of the palette asked for, until the :new line ends. */
  private repoHint: string | null = null;
  private cache: { v: number; data: ListData } | null = null;
  private mq: MediaQueryList | null = null;

  constructor() {
    this.st = {
      zone: "list", mode: "NORMAL", cur: null, curParent: null, curIndex: 0, sel: null, tabs: [], split: null, split2: null,
      gfold: {}, group: loadStr("slipway.group") === "repo" ? "repo" : "attention", lsort: "default", marks: loadMarks(), prev: null, msg: null, last: null,
      ov: null, cmd: null, search: { q: "", origin: null }, icur: 0, review: null, osort: ["state", 1], ofilter: "all", ocur: 0,
    // The details panel starts collapsed so the session gets the room; ␣i opens it (remembered).
      inspOn: loadStr("slipway.insp") === "1", rvterm: false, view: "focus", hist: [], themePref: loadPref(), fit: loadStr("slipway.fit") !== "0",
      pend: fresh(), wk: null, toast: null, insEsc: false,
    };
    this.applyPalette(this.st.themePref);
  }

  // ---- subscription -------------------------------------------------------------------

  subscribe = (cb: () => void) => { this.listeners.add(cb); return () => { this.listeners.delete(cb); }; };
  getVersion = () => this.version;
  emit() {
    this.version++;
    this.cache = null;
    this.normalize();
    this.watchSeen();
    for (const l of [...this.listeners]) l();
  }

  /** A finished session that stays in the main pane for a moment counts as seen: it leaves "your turn" for "Done". */
  private watchSeen() {
    const st = this.st;
    const v = st.view === "focus" && !st.review ? this.selVM() : null;
    const key = v && v.s.state === "done" && !this.seenSet.has(seenKey(v.s)) ? seenKey(v.s) : null;
    if (key === this.seenWatch) return;
    clearTimeout(this.seenTimer);
    this.seenWatch = key;
    if (!key) return;
    this.seenTimer = setTimeout(() => {
      this.seenWatch = null;
      const now = this.selVM();
      const visible = typeof document === "undefined" || document.visibilityState !== "hidden";
      if (!visible || !now || this.st.view !== "focus" || this.st.review || seenKey(now.s) !== key || now.s.state !== "done") return this.watchSeen();
      this.markSeen(key);
    }, SEEN_AFTER_MS);
  }
  private markSeen(key: string) {
    this.seenSet.add(key);
    this.seenMap[key] = nowS();
    saveSeen(this.seenMap);
    this.emit();
  }

  // ---- lifecycle and connection -----------------------------------------------------------

  start() {
    this.tickTimer = setInterval(() => { this.now = nowS(); this.emit(); }, 15000);
    if (typeof matchMedia === "function") {
      this.mq = matchMedia("(prefers-color-scheme: dark)");
      this.mq.addEventListener("change", this.onScheme);
    }
    this.connect();
  }
  stop() {
    this.gen++;
    clearInterval(this.tickTimer);
    this.mq?.removeEventListener("change", this.onScheme);
    this.client?.close();
    this.client = null;
  }
  private onScheme = () => { if (this.st.themePref === AUTO) { this.applyPalette(AUTO); this.emit(); } };

  private connect() {
    const gen = ++this.gen;
    this.conn = { status: "connecting" };
    this.emit();
    const again = () => setTimeout(() => { if (gen === this.gen) this.connect(); }, 1500);
    openTransport(this.settings)
      .then(async (t) => {
        if (gen !== this.gen) return t.close();
        const c = new SlipwayClient(t);
        c.onClose((r) => {
          if (gen !== this.gen) return;
          this.client = null;
          this.conn = { status: "offline", error: r };
          this.emit();
          again();
        });
        c.onEvent((e) => {
          if (e.event !== "changed" || gen !== this.gen) return;
          this.refetch(c);
          if (e.what.includes("notes")) { this.notesTick++; this.onNotesChanged(); }
        });
        await c.request({ method: "subscribe" });
        if (gen !== this.gen) return c.close();
        this.client = c;
        this.conn = { status: "online" };
        this.emit();
        this.refetch(c);
      })
      .catch((e: Error) => {
        if (gen !== this.gen) return;
        this.conn = { status: "offline", error: e.message };
        this.emit();
        again();
      });
  }

  /** G-4: refetch only when the server says something changed. */
  private refetch(c: SlipwayClient | null = this.client): Promise<void> {
    if (!c) return Promise.resolve();
    const f = this.fetching;
    if (f.busy) { f.dirty = true; return Promise.resolve(); }
    f.busy = true;
    return c.request<Snapshot>({ method: "snapshot" })
      .then((s) => this.applySnapshot(s))
      .catch((e: Error) => this.say(e.message, "err"))
      .finally(() => { f.busy = false; if (f.dirty) { f.dirty = false; void this.refetch(c); } });
  }

  private applySnapshot(s: Snapshot) {
    const before = this.lastStates;
    this.snap = s;
    this.now = Math.max(this.now, s.generated);
    // A pane we started that the server now reports as a session: the session takes its place.
    const all = [...s.sections.flatMap((x) => x.sessions), ...s.repos.flatMap((r) => [...r.sessions, ...r.untracked])];
    for (const x of [...this.extras]) {
      const real = all.find((a) => a.pane && a.pane === x.pane);
      if (real) this.renameSession(x.id, real.id);
      if (real || nowS() - x.since > 90) this.extras = this.extras.filter((e) => e.id !== x.id);
    }
    // States that need you or that finished: say so (not on the first snapshot).
    const states = new Map(all.map((a) => [a.id, a.state] as const));
    if (before.size) {
      for (const a of all) {
        const was = before.get(a.id);
        if (was === a.state || !was) continue;
        if (a.state === "input") {
          this.toast("needs you · " + cleanTitle(a.title), (a.detail || "waiting for input") + " · ]q jumps");
          if (typeof document !== "undefined" && !document.hasFocus()) notifyOs("needs you · " + cleanTitle(a.title), a.detail || "waiting for input");
        } else if (a.state === "done" && was === "working") this.toast("your turn · " + cleanTitle(a.title), "finished · ]d jumps");
      }
    }
    this.lastStates = states;
    this.foldOver = {};
    this.emit();
    const n = this.counts().input;
    if (n !== this.badge) { this.badge = n; setBadge(n); }
  }

  private renameSession(from: string, to: string) {
    const st = this.st;
    st.tabs = st.tabs.map((t) => (t === from ? to : t));
    if (st.sel === from) st.sel = to;
    if (st.split2 === from) st.split2 = to;
    if (st.cur === "session:" + from) st.cur = "session:" + to;
    if (st.prev === "session:" + from) st.prev = "session:" + to;
    st.marks = renameMarks(st.marks, from, to);
    saveMarks(st.marks);
  }

  private onNotesChanged() {
    const rv = this.st.review;
    if (rv) void this.loadReviewNotes(rv);
    for (const sid of Object.keys(this.notes)) void this.loadNotes(sid, true);
  }

  async loadNotes(sid: string, force = false) {
    if (!this.client || sid.startsWith("pane:")) return;
    if (!force && this.notes[sid]) return;
    try {
      this.notes[sid] = await this.client.request<Note[]>({ method: "notes", params: { owner: sid } });
      this.emit();
    } catch { /* the session may be gone */ }
  }

  // ---- small helpers --------------------------------------------------------------------------

  say(t: string, k: "" | "ok" | "err" = "") {
    this.st.msg = { t, k };
    clearTimeout(this.msgTimer);
    this.msgTimer = setTimeout(() => { this.st.msg = null; this.emit(); }, 6000);
    this.emit();
  }
  toast(title: string, body: string) {
    this.st.toast = { title, body };
    clearTimeout(this.toastTimer);
    this.toastTimer = setTimeout(() => { this.st.toast = null; this.emit(); }, 6000);
  }

  /** Calls the server; failures are shown, the result is undefined then. */
  async call<T>(c: Parameters<SlipwayClient["request"]>[0]): Promise<T | undefined> {
    if (!this.client) { this.say("not connected", "err"); return undefined; }
    try { return (await this.client.request<T>(c)) as T; }
    catch (e) { this.say((e as Error).message, "err"); return undefined; }
  }

  // ---- derived data -----------------------------------------------------------------------------

  data(): ListData {
    if (this.cache?.v === this.version) return this.cache.data;
    const empty: Snapshot = { generated: this.now, default_harness: "claude", installed: [], sections: [], repos: [], all_sessions: null, all_sessions_folded: true, messages: [] };
    const data = buildList(this.snap ?? empty, {
      group: this.st.group, sort: this.st.lsort, gfold: this.st.gfold, now: this.now, extra: this.extras, foldOver: this.foldOver, seen: this.seenSet,
    });
    this.cache = { v: this.version, data };
    return data;
  }
  rows(): LRow[] { return this.data().rows; }
  curIdx(): number {
    const rows = this.rows();
    const i = rows.findIndex((r) => r.k === this.st.cur);
    return i >= 0 ? i : locate(rows, this.st.cur, this.st.curParent, this.st.curIndex);
  }
  curRow(): LRow | undefined { return this.rows()[this.curIdx()]; }
  vm(id: string | null): SessionVM | null { return id ? (this.data().vms.find((v) => v.id === id) ?? null) : null; }
  selVM(): SessionVM | null { return this.vm(this.st.sel); }
  split2VM(): SessionVM | null { return this.vm(this.st.split2); }
  ov(): OvRow[] { return ovRows(this.data(), this.now, this.st.ofilter, this.st.osort); }
  /** The session an action applies to: the cursor's, the second pane's, or the one shown. */
  curSession(): SessionVM | null {
    if (this.st.zone === "term2") return this.split2VM();
    if (this.st.zone === "ov") { const x = this.ov()[this.st.ocur]; return x?.vm ?? null; }
    if (this.st.zone === "list") { const r = this.curRow(); if (r && (r.t === "session" || r.t === "wt")) return r.vm; }
    return this.selVM() ?? (() => { const r = this.curRow(); return r && (r.t === "session" || r.t === "wt") ? r.vm : null; })();
  }
  cards(): Worktree[] {
    const s = this.selVM();
    return s ? [s.own, ...(s.open ? s.touched : [])] : [];
  }
  /** The status line's numbers: the same lanes as the list groups, so the counts and the groups agree. */
  counts() { return countLanes(this.data().vms); }
  ctx(): CmdCtx {
    const d = this.data();
    return {
      sections: (this.snap?.sections ?? []).map((s) => s.name),
      sessions: d.vms.map((v) => ({ name: v.name, word: KIND_WORD[v.kind] })),
      repos: (this.snap?.repos ?? []).map((r) => r.name),
      harnesses: this.snap?.installed ?? [],
      themes: THEME_NAMES.map((n) => ({ name: n, note: THEMES[n]!.note })),
    };
  }
  paneOf(zone: Zone): string | null {
    const v = zone === "term2" ? this.split2VM() : this.selVM();
    return v?.s.pane ?? null;
  }

  /** Keeps the cursor and the second pane valid after the rows changed (T-7). */
  private normalize() {
    const st = this.st;
    const d = this.data();
    if (d.rows.length) {
      let i = d.rows.findIndex((r) => r.k === st.cur);
      if (i < 0 && st.cur === null) i = d.rows.findIndex((r) => r.t === "session"); // the first session, once there is one
      else if (i < 0) i = locate(d.rows, st.cur, st.curParent, st.curIndex);
      if (i >= 0) {
        const r = d.rows[i]!;
        if (st.cur !== r.k) {
          st.cur = r.k;
          if (r.t === "session" || r.t === "wt") st.sel = r.vm.id;
        }
        st.curParent = r.parent;
        st.curIndex = i;
        if (!st.sel && (r.t === "session" || r.t === "wt")) st.sel = r.vm.id;
      }
    }
    st.tabs = st.tabs.filter((t) => d.vms.some((v) => v.id === t));
    if (st.sel && !d.vms.some((v) => v.id === st.sel)) {
      st.sel = null;
      const r = d.rows[st.curIndex];
      if (r && (r.t === "session" || r.t === "wt")) st.sel = r.vm.id;
    }
    if (st.split2 && (st.split2 === st.sel || !d.vms.some((v) => v.id === st.split2))) st.split2 = null;
    if (st.split && !st.split2) st.split = null;
    if (st.zone === "term2" && !st.split) st.zone = "term";
    st.ocur = clamp(st.ocur, 0, Math.max(0, this.ovLen() - 1));
    st.icur = clamp(st.icur, 0, Math.max(0, this.cards().length - 1));
  }
  private ovLen() { return this.st.view === "overview" ? ovRows(this.data(), this.now, this.st.ofilter, this.st.osort).length : 0; }

  // ---- cursor ----------------------------------------------------------------------------------------

  setCur(k: string, jump = false) {
    const st = this.st;
    if (jump && st.cur !== k) st.prev = st.cur;
    st.cur = k;
    const r = this.rows().find((x) => x.k === k);
    if (r && (r.t === "session" || r.t === "wt")) { st.sel = r.vm.id; st.icur = 0; }
    this.emit();
  }

  /** The groups and sessions that hide a row, from the snapshot with everything opened. */
  private ancestors(key: string): string[] {
    const snap = this.snap;
    if (!snap) return [];
    const open: Snapshot = {
      ...snap, all_sessions_folded: false,
      sections: snap.sections.map((s) => ({ ...s, folded: false })), repos: snap.repos.map((r) => ({ ...r, folded: false })),
    };
    const rows = buildList(open, { group: this.st.group, sort: this.st.lsort, gfold: { "g:idle": false }, now: this.now, extra: this.extras, seen: this.seenSet }).rows;
    const out: string[] = [];
    let r = rows.find((x) => x.k === key);
    while (r && r.parent) { out.push(r.parent); const p: string = r.parent; r = rows.find((x) => x.k === p); }
    return out;
  }

  /** Opens whatever hides the row, then puts the cursor on it. */
  toRow(k: string) {
    const st = this.st;
    const rows = this.rows();
    if (!rows.some((r) => r.k === k)) {
      for (const a of this.ancestors(k)) {
        const row = rows.find((r) => r.k === a);
        if (row?.t === "group" && row.g.folded) { if (row.g.server) this.serverFold(a, false); else st.gfold[a] = false; }
        else if (a.startsWith("session:") || a.startsWith("all:")) { if (!rows.some((r) => r.k === a)) this.serverFold(a, false); }
      }
      // sessions that are hidden under a folded session row's own group are handled above; open the session for worktree rows
      if (k.startsWith("wt:")) this.serverFold("session:" + k.split(":")[1], false);
    }
    st.zone = "list";
    st.view = "focus";
    st.review = null;
    st.rvterm = false;
    this.setCur(k, true);
  }

  // ---- folds ----------------------------------------------------------------------------------------------

  /** A fold of the server (sections, repos, all, session worktrees), shown at once and then confirmed. */
  serverFold(key: string, folded: boolean): Promise<void> {
    this.foldOver[key] = folded;
    this.emit();
    return this.call({ method: "fold", params: { key, folded } }).then((r) => {
      if (r === undefined) { delete this.foldOver[key]; this.emit(); return; }
      return this.refetch();
    });
  }

  fold(op: "o" | "c" | "a") {
    const st = this.st;
    const r = this.curRow();
    if (!r) return;
    const want = (cur: boolean) => (op === "o" ? true : op === "c" ? false : !cur);
    if (st.zone === "insp") {
      const s = this.selVM();
      if (s && s.touched.length) void this.serverFold("session:" + s.id, !want(s.open));
      else if (s) this.say(s.name + " touched no other worktrees");
      if (!want(!!s?.open)) st.icur = 0;
      return;
    }
    if (r.t === "group") {
      const open = !r.g.folded;
      const folded = !want(open);
      if (r.g.server) void this.serverFold(r.k, folded); else { st.gfold[r.k] = folded; this.emit(); }
      return;
    }
    if (r.t === "hrepo" || r.t === "hwt") { void this.serverFold(r.k, !want(!r.folded)); return; }
    if (r.t === "session" || r.t === "wt") {
      const s = r.vm;
      if (op === "c" && !s.open && r.t === "session") {
        const g = this.rows().find((x) => x.k === r.parent);
        if (g?.t === "group") { if (g.g.server) void this.serverFold(g.k, true); else { st.gfold[g.k] = true; } this.setCur(g.k); }
        return;
      }
      if (!s.touched.length) return this.say(s.name + " touched no other worktrees");
      const nv = want(s.open);
      void this.serverFold("session:" + s.id, !nv);
      if (!nv && r.t === "wt") this.setCur("session:" + s.id);
    }
  }

  foldAll(open: boolean) {
    const st = this.st;
    const d = this.data();
    if (open) {
      for (const v of d.vms) if (v.touched.length && !v.open) void this.serverFold("session:" + v.id, false);
      st.gfold = Object.fromEntries(Object.keys(st.gfold).map((k) => [k, false]));
      this.say("all touched worktrees shown", "ok");
    } else {
      for (const v of d.vms) if (v.open) void this.serverFold("session:" + v.id, true);
      const r = this.curRow();
      if (r?.t === "wt") this.setCur("session:" + r.vm.id);
      st.icur = 0;
      this.say("touched worktrees hidden", "ok");
    }
    this.emit();
  }

  // ---- motions ----------------------------------------------------------------------------------------------

  private scrollPane(zone: Zone, lines: number) {
    const pane = this.paneOf(zone);
    if (pane && this.client) void this.client.request({ method: "scroll", params: { pane, lines } }).catch(() => {});
  }
  private reviewLines() {
    const rv = this.st.review;
    return rv?.data ? flatLines(rv.data.files[rv.fi]) : [];
  }
  vmove(d: number) {
    const st = this.st;
    if (st.zone === "list") { const rows = this.rows(); const r = rows[clamp(this.curIdx() + d, 0, rows.length - 1)]; if (r) this.setCur(r.k); }
    else if (st.zone === "ov") { st.ocur = clamp(st.ocur + d, 0, Math.max(0, this.ov().length - 1)); this.emit(); }
    else if (st.zone === "insp") { st.icur = clamp(st.icur + d, 0, Math.max(0, this.cards().length - 1)); this.emit(); }
    else if (st.zone === "term" || st.zone === "term2") this.scrollPane(st.zone, d * 3);
    else if (st.zone === "review" && st.review) { st.review.li = clamp(st.review.li + d, 0, Math.max(0, this.reviewLines().length - 1)); this.emit(); }
  }
  vgoto(i: number | null) {
    const st = this.st;
    const last = this.vlast();
    const to = i === null ? last : clamp(i, 0, last);
    if (st.zone === "list") { const r = this.rows()[to]; if (r) { if (st.cur !== r.k) st.prev = st.cur; this.setCur(r.k); } }
    else if (st.zone === "ov") { st.ocur = to; this.emit(); }
    else if (st.zone === "insp") { st.icur = to; this.emit(); }
    else if (st.zone === "term" || st.zone === "term2") this.scrollPane(st.zone, i === 0 ? -100000 : 100000);
    else if (st.zone === "review" && st.review) { st.review.li = to; this.emit(); }
  }
  private vlast(): number {
    const st = this.st;
    return st.zone === "list" ? this.rows().length - 1 : st.zone === "ov" ? this.ov().length - 1 : st.zone === "insp" ? this.cards().length - 1
      : st.zone === "review" ? this.reviewLines().length - 1 : 1e9;
  }

  zoneOrder(): Zone[] {
    if (this.st.review) return this.st.rvterm ? ["review", "term"] : ["review"];
    return ["list", "term", ...(this.st.split ? ["term2" as const] : []), ...(this.st.inspOn ? ["insp" as const] : [])];
  }
  focusDir(d: number) {
    const st = this.st;
    if (st.view === "overview" || (st.review && !st.rvterm)) return;
    const z = this.zoneOrder();
    const i = z.indexOf(st.zone);
    st.zone = z[clamp((i < 0 ? 0 : i) + d, 0, z.length - 1)]!;
    this.emit();
  }
  nextPane() {
    const z = this.zoneOrder();
    this.st.zone = z[(z.indexOf(this.st.zone) + 1) % z.length]!;
    this.emit();
  }

  // ---- sessions, tabs, panes ----------------------------------------------------------------------------------

  openSession(vm: SessionVM | null, insert: boolean) {
    const st = this.st;
    if (!vm) return;
    st.sel = vm.id;
    if (!st.tabs.includes(vm.id)) st.tabs.push(vm.id);
    st.view = "focus";
    st.review = null;
    st.rvterm = false;
    if (st.split2 === vm.id) st.split2 = st.tabs.find((x) => x !== vm.id) ?? null;
    st.zone = "term";
    if (insert) this.enterInsert(); else this.emit();
  }
  enterInsert() {
    const st = this.st;
    const pane = this.paneOf(st.zone === "term2" ? "term2" : "term");
    if (!pane) return this.say("this session has no pane to type into", "err");
    if (st.zone !== "term2") st.zone = "term";
    st.mode = "INSERT";
    if (!st.rvterm) st.review = null; // the terminal beside a review keeps the review
    this.emit();
  }
  /** NORMAL mode, staying in the terminal (⌃[ and ⌃\ ⌃n): j k scroll the pane. */
  leaveInsert() { this.st.mode = "NORMAL"; this.st.insEsc = false; this.emit(); }
  /** ⌃q: out of INSERT and back to the list, with the cursor on the session (or back in the review beside its terminal). */
  backToList() {
    const st = this.st;
    st.mode = "NORMAL";
    st.insEsc = false;
    if (st.review) { st.zone = "review"; return this.emit(); }
    const id = st.sel;
    const r = this.curRow();
    if (id && !((r?.t === "session" || r?.t === "wt") && r.vm.id === id) && this.vm(id)) return this.toRow("session:" + id);
    st.zone = "list";
    this.emit();
  }
  goInsert() {
    const s = this.curSession();
    if (!s) return;
    const st = this.st;
    if (st.zone !== "term2") { st.sel = s.id; st.zone = "term"; }
    st.view = "focus";
    if (!st.tabs.includes(s.id)) st.tabs.push(s.id);
    this.enterInsert();
  }

  tabGo(n: number) {
    const t = this.st.tabs;
    if (!t.length) return this.say("no tabs open: press ⏎ on a session", "err");
    const id = t[clamp(n, 0, t.length - 1)]!;
    this.toRow("session:" + id);
    this.st.sel = id;
    this.emit();
  }
  tabNext(dir: 1 | -1) {
    const t = this.st.tabs;
    if (!t.length) return this.tabGo(0);
    const i = t.indexOf(this.st.sel ?? "");
    this.tabGo(((i < 0 ? (dir > 0 ? -1 : 0) : i) + dir + t.length) % t.length);
  }
  closeTab() {
    const st = this.st;
    const i = st.tabs.indexOf(st.sel ?? "");
    if (i < 0) return this.say("no tab to close", "err");
    const gone = this.selVM();
    st.tabs.splice(i, 1);
    this.say("closed tab " + (gone?.name ?? ""), "ok");
    const n = st.tabs[Math.min(i, st.tabs.length - 1)];
    if (n) this.toRow("session:" + n); else this.emit();
  }
  /** ⌃w v / ⌃w s / :vsplit [name]: without a name, a list asks which session goes in the second pane (the alternate one first). */
  doSplit(kind: "v" | "s", other?: string) {
    const st = this.st;
    if (st.view === "overview") return;
    if (st.review) return this.reviewTerminal();
    const s = this.selVM();
    if (!s) return this.say("no session to split", "err");
    const d = this.data();
    if (other) {
      const o = d.vms.find((v) => v.name === other) ?? d.vms.find((v) => v.name.toLowerCase().startsWith(other.toLowerCase()));
      if (!o) return this.say("no session: " + other, "err");
      return this.applySplit(kind, s, o);
    }
    const cands = splitCandidates(d.vms, s.id, st.tabs, idOfKey(st.prev));
    if (!cands.length) return this.say("no second session to show", "err");
    this.pick("Second pane (" + (kind === "v" ? "vertical" : "horizontal") + " split)", cands.map((v, i) => ({ label: v.name, hint: (i === 0 && v.id === idOfKey(st.prev) ? "alternate · " : "") + KIND_WORD[v.kind] })),
      (i) => { this.closeOv(); this.applySplit(kind, s, cands[i]!); });
  }
  private applySplit(kind: "v" | "s", s: SessionVM, o: SessionVM) {
    const st = this.st;
    st.split = kind;
    st.split2 = o.id;
    if (!st.tabs.includes(s.id)) st.tabs.push(s.id);
    this.say((kind === "v" ? "vertical" : "horizontal") + " split · second pane shows " + o.name + " · ⌃w l moves there", "ok");
  }
  /** ⌃w v inside a review: the review session's terminal beside the diff (⌃w c closes it again). */
  private reviewTerminal() {
    const st = this.st;
    const rv = st.review!;
    const s = rv.sid ? this.vm(rv.sid) : null;
    if (!s) return this.say("this worktree has no session to show", "err");
    if (!s.s.pane) return this.say(s.name + " has no pane to show", "err");
    st.sel = s.id;
    st.rvterm = !st.rvterm;
    if (!st.rvterm && st.zone === "term") st.zone = "review";
    this.say(st.rvterm ? "terminal beside the review · ⌃w l moves there · ⌃w c closes it" : "terminal closed", "ok");
  }
  closeSplit() {
    const st = this.st;
    if (st.rvterm) { st.rvterm = false; if (st.mode === "INSERT") st.mode = "NORMAL"; st.zone = "review"; return this.emit(); }
    st.split = null; st.split2 = null;
    if (st.zone === "term2") st.zone = "term";
    this.emit();
  }

  // ---- jumps and marks -----------------------------------------------------------------------------------------------

  /** ]q / [q (needs you) and ]d / [d (your turn: finished, not looked at yet). */
  nextState(state: "input" | "done", dir: 1 | -1) {
    const rows = this.rows();
    const ci = this.curIdx();
    const word = state === "done" ? "your turn" : "needs you";
    const ok = (v: SessionVM) => (state === "input" ? v.s.state === "input" : v.kind === "done");
    const hit = (i: number) => { const r = rows[i]; return !!r && r.t === "session" && ok(r.vm); };
    const mark = (dir > 0 ? "]" : "[") + " " + word + ": ";
    const i = nextIndex(rows.length, ci, dir, hit);
    if (i === null) {
      const vms = this.data().vms.filter(ok);
      if (!vms.length) return this.say("no session " + (state === "input" ? "needs you" : "is your turn"), "err");
      const cur = this.st.sel;
      const at = vms.findIndex((v) => v.id === cur);
      const pick = vms[(at + dir + vms.length) % vms.length]!;
      this.toRow("session:" + pick.id);
      return this.say(mark + pick.name);
    }
    const r = rows[i] as Extract<LRow, { t: "session" }>;
    this.toRow(r.k);
    this.say(mark + r.vm.name);
  }
  /** ]p / [p: the next PR that needs action (CI failing or changes requested first, then approved and green). */
  nextPr(dir: 1 | -1) {
    const rows = this.rows();
    const i = nextPrTarget(rows, this.curIdx(), dir);
    if (i === null) return this.say("no PR needs action", "err");
    const r = rows[i]!;
    this.toRow(r.k);
    const w = rowWorktree(r)!;
    this.say((dir > 0 ? "]" : "[") + " PR #" + w.pr!.number + " " + (PR_SHORT[w.pr!.kind] ?? w.pr!.kind) + (w.pr!.ci === "failing" ? ", CI failing" : "") + ": " + w.name);
  }
  /** ]l / [l: the next landed worktree (the server's verdict, C-11). */
  nextLanded(dir: 1 | -1) {
    const rows = this.rows();
    const i = nextIndex(rows.length, this.curIdx(), dir, (j) => isLandedRow(rows[j]!));
    if (i === null) return this.say("nothing has landed", "err");
    const r = rows[i]!;
    this.toRow(r.k);
    this.say((dir > 0 ? "]" : "[") + " landed: " + rowWorktree(r)!.name + " · ␣x cleans up");
  }
  setMarkHere(letter: string) {
    if (!validMark(letter)) return this.say("mark: a-z", "err");
    const s = this.curSession();
    if (!s) return this.say("no session here", "err");
    this.st.marks = setMark(this.st.marks, letter, s.id);
    saveMarks(this.st.marks);
    this.say("mark " + letter + " → " + s.name + "  (jump with '" + letter + ")", "ok");
  }
  gotoMark(letter: string) {
    const id = this.st.marks[letter];
    if (!id) return this.say("mark " + letter + " not set", "err");
    if (!this.vm(id)) return this.say("mark " + letter + ": that session is gone", "err");
    this.toRow("session:" + id);
  }
  marksOfSession(id: string) { return marksOf(this.st.marks, id); }

  // ---- search ------------------------------------------------------------------------------------------------------------

  private searchList(): string[] {
    return this.st.zone === "ov" ? this.ov().map((x) => x.name + " " + x.branch + " " + x.repo) : this.rows().map(rowText);
  }
  searchNext(dir: 1 | -1) {
    const q = this.st.search.q.toLowerCase();
    if (!q) return this.say("no previous search", "err");
    const L = this.searchList();
    const cur = this.st.zone === "ov" ? this.st.ocur : this.curIdx();
    const i = nextIndex(L.length, cur, dir, (j) => L[j]!.toLowerCase().includes(q));
    if (i === null) return this.say("pattern not found: " + this.st.search.q, "err");
    if (this.st.zone === "ov") { this.st.ocur = i; this.emit(); } else this.setCur(this.rows()[i]!.k, true);
    this.say("/" + this.st.search.q + "  [" + (i + 1) + "/" + L.length + "]");
  }
  private incSearch(text: string) {
    const st = this.st;
    st.search.q = text;
    const q = text.toLowerCase();
    if (!q) return;
    if (st.zone === "ov") {
      const origin = typeof st.search.origin === "number" ? st.search.origin : 0;
      const L = this.ov();
      const i = L.findIndex((x, n) => n >= origin && (x.name + " " + x.branch + " " + x.repo).toLowerCase().includes(q));
      if (i >= 0) st.ocur = i;
      return;
    }
    const rows = this.rows();
    const o = Math.max(0, rows.findIndex((x) => x.k === st.search.origin));
    for (let n = 0; n < rows.length; n++) {
      const r = rows[(o + n) % rows.length]!;
      if (rowText(r).toLowerCase().includes(q)) { st.cur = r.k; if (r.t === "session" || r.t === "wt") st.sel = r.vm.id; return; }
    }
  }

  // ---- palette ------------------------------------------------------------------------------------------------------------------

  private applyPalette(pref: string) { applyTheme(resolveTheme(pref, systemDark())); }
  themeName(): string { return resolveTheme(this.st.themePref, systemDark()); }
  setTheme(pref: string, preview = false) {
    this.applyPalette(pref);
    if (!preview) {
      this.st.themePref = pref;
      savePref(pref);
    }
    this.emit();
  }
  /** The palette on screen right now (a preview counts). */
  shownTheme(): string {
    const o = this.st.ov;
    if (o?.kind === "theme") return resolveTheme(themeItems()[o.i] ?? AUTO, systemDark());
    return this.themeName();
  }

  // ---- overlays ------------------------------------------------------------------------------------------------------------------

  openFind() { this.st.ov = { kind: "find", q: "", i: 0 }; this.st.mode = "FIND"; this.emit(); }
  openThemePicker() {
    const items = themeItems();
    this.st.ov = { kind: "theme", i: Math.max(0, items.indexOf(this.st.themePref)), orig: this.st.themePref };
    this.st.mode = "PICK";
    this.emit();
  }
  openHelp() { this.st.ov = { kind: "help" }; this.st.mode = "HELP"; this.emit(); }
  openSettings() { this.st.ov = { kind: "settings" }; this.st.mode = "SETTINGS"; this.emit(); }
  closeOv(cancel = false) {
    const o = this.st.ov;
    if (o?.kind === "theme" && cancel) this.applyPalette(o.orig);
    this.st.ov = null;
    this.st.mode = "NORMAL";
    this.emit();
  }
  pick(title: string, items: { label: string; hint?: string }[], onPick: (i: number) => void) {
    this.st.ov = { kind: "pick", title, items, i: 0, onPick };
    this.st.mode = "PICK";
    this.emit();
  }
  confirm(text: string, yes: string, onYes: () => void) {
    this.st.ov = { kind: "confirm", text, yes, onYes };
    this.st.mode = "CONFIRM";
    this.emit();
  }
  saveSettings(s: Settings) {
    saveSettings(s);
    this.settings = s;
    this.closeOv();
    this.client?.close();
    this.connect();
  }

  /** The palette (␣f): every word of the query matches in any order, loosely; sessions that need you come first, then the best match. */
  findItems(q: string): FindItem[] {
    const out: FindItem[] = [];
    const d = this.data();
    const rank = <T,>(xs: { item: T; text: string; first?: boolean }[], max: number): T[] =>
      xs.map((x, i) => ({ x, i, s: fuzzyScore(q, x.text) }))
        .filter((e): e is { x: typeof e.x; i: number; s: number } => e.s !== null)
        .sort((a, b) => Number(!!b.x.first) - Number(!!a.x.first) || b.s - a.s || a.i - b.i)
        .slice(0, max).map((e) => e.x.item);
    for (const v of rank(d.vms.map((v) => ({ item: v, first: v.s.state === "input", text: v.name + " " + v.branch + " " + (v.repo ?? "") + " " + KIND_WORD[v.kind] + prWords(v.own) })), 40)) {
      out.push({ g: "Sessions", icon: "session", label: v.name, hint: KIND_WORD[v.kind] + " · " + dur(this.now - v.s.since), run: () => this.toRow("session:" + v.id), alt: () => { this.toRow("session:" + v.id); this.openSession(this.vm(v.id), true); } });
    }
    const seen = new Set<string>();
    const wts: { w: Worktree; key: string; idle: boolean }[] = [
      ...d.idle.map((i) => ({ w: i.w, key: "idle:" + i.w.path, idle: true })),
      ...d.vms.flatMap((v) => v.touched.map((w) => ({ w, key: "wt:" + v.id + ":" + w.path, idle: false }))),
    ].filter((x) => !seen.has(x.w.path) && !!seen.add(x.w.path));
    for (const x of rank(wts.map((x) => ({ item: x, text: x.w.name + " " + (x.w.branch ?? "") + prWords(x.w) })), 40)) {
      out.push({ g: "Worktrees", icon: "folder", label: x.w.name, hint: (x.idle ? "idle · ⇧⏎ continues · " : "") + (x.w.branch ?? ""), run: () => this.toRow(x.key), alt: x.idle ? () => this.continueIdle(x.w) : undefined });
    }
    if (q.trim()) {
      for (const x of rank(wts.filter((x) => x.idle).map((x) => ({ item: x, text: "continue " + x.w.name + " " + (x.w.branch ?? "") })), 10)) {
        out.push({ g: "Actions", icon: "term", label: "continue " + x.w.name, hint: "idle worktree · starts its session", run: () => this.continueIdle(x.w) });
      }
      for (const r of rank((this.snap?.repos ?? []).filter((r) => r.root).map((r) => ({ item: r, text: "new worktree in " + r.name })), 10)) {
        out.push({ g: "Actions", icon: "term", label: "new worktree in " + r.name, hint: "repo · asks for a branch name", run: () => this.newWorktreeIn(r.root!, r.name) });
      }
    }
    for (const [nm, c] of [["review", "review"], ["clean", "clean up"], ["send", "send notes"], ["overview", "overview"], ["colorscheme", "colorscheme"], ["help", "key map"], ["all", "all sessions"], ["refresh", "refresh"], ["connect", "connection"]]) {
      if (fuzzyScore(q, nm! + " " + c!) !== null) out.push({ g: "Commands", icon: "term", label: ":" + nm, hint: c!, run: () => this.runCmd(nm!) });
    }
    return out;
  }
  private continueIdle(w: Worktree) {
    this.say("continuing " + w.name + " in the background", "ok");
    this.startWorktree(w.path, null);
  }
  /** "new worktree in <repo>" from the palette: the :new line opens, the branch name is all that's left to type. */
  private newWorktreeIn(root: string, name: string) {
    this.repoHint = root;
    this.startCmd(":", "new ");
    this.say("new worktree in " + name + ": type the branch name", "ok");
  }

  // ---- review -----------------------------------------------------------------------------------------------------------------------

  reviewTarget(): { w: Worktree; owner: string; sid: string | null } | null {
    const st = this.st;
    if (st.zone === "insp") {
      const s = this.selVM();
      const w = this.cards()[st.icur];
      return s && w ? { w, owner: s.id, sid: s.id } : null;
    }
    const r = this.curRow();
    if (st.zone === "ov") {
      const x = this.ov()[st.ocur];
      if (x?.vm) return { w: x.vm.own, owner: x.vm.id, sid: x.vm.id };
      if (x?.w) return { w: x.w, owner: notesOwner(null, x.w.path), sid: null };
    }
    if (r?.t === "wt") return { w: r.w, owner: r.vm.id, sid: r.vm.id };
    if (r?.t === "idle") return { w: r.w, owner: notesOwner(null, r.w.path), sid: null };
    if (r?.t === "hwt") return { w: { path: r.wt.path, name: r.wt.name, branch: null, how: "own", changes: false, pr: null, notes: 0, last_chat: null, last_harness: null }, owner: notesOwner(null, r.wt.path), sid: null };
    const s = r?.t === "session" ? r.vm : this.selVM();
    return s ? { w: s.own, owner: s.id, sid: s.id } : null;
  }
  doReview(t = this.reviewTarget()) {
    if (!t) return this.say("nothing to review here", "err");
    const st = this.st;
    const rv: ReviewState = { worktree: t.w.path, owner: t.owner, name: t.w.name, sid: t.sid, fi: 0, li: 0, anchor: null, zprev: st.zone === "review" ? "list" : st.zone, data: null, error: null, notes: [] };
    st.review = rv;
    st.rvterm = false;
    st.zone = "review";
    st.mode = "NORMAL";
    st.view = "focus";
    if (t.sid && this.vm(t.sid)) st.sel = t.sid; // the terminal beside the review (⌃w v) shows this session
    this.emit();
    void this.loadReview(rv, true);
  }
  /** Fetches the diff; the cursor starts on the first changed line (`first`) or stays where it was (reload). */
  private async loadReview(rv: ReviewState, first: boolean) {
    const st = this.st;
    const r = await this.call<Review>({ method: "review", params: { worktree: rv.worktree, owner: rv.owner } });
    if (st.review !== rv) return;
    if (!r) { if (first) rv.error = "the review could not be loaded"; this.emit(); return; }
    rv.data = { ...r, files: Array.isArray(r.files) ? r.files : [] };
    rv.notes = Array.isArray(r.notes) ? r.notes : [];
    rv.anchor = null;
    if (first) { rv.fi = 0; rv.li = startLine(flatLines(rv.data.files[0])); }
    else {
      rv.fi = clamp(rv.fi, 0, Math.max(0, rv.data.files.length - 1));
      rv.li = clamp(rv.li, 0, Math.max(0, flatLines(rv.data.files[rv.fi]).length - 1));
      this.say("review reloaded · " + rv.data.files.length + " files", "ok");
    }
    this.emit();
  }
  reloadReview() {
    const rv = this.st.review;
    if (rv) void this.loadReview(rv, false);
  }
  private async loadReviewNotes(rv: ReviewState) {
    if (!this.client) return;
    try {
      const n = await this.client.request<Note[]>({ method: "notes", params: { owner: rv.owner } });
      if (this.st.review === rv) { rv.notes = n.filter((x) => x.worktree === rv.worktree); this.emit(); }
    } catch { /* ignore */ }
  }
  closeReview() {
    const st = this.st;
    const z = st.review?.zprev ?? "list";
    st.review = null;
    st.rvterm = false;
    if (st.mode === "INSERT") st.mode = "NORMAL";
    st.zone = z === "review" || (z === "term2" && !st.split) ? "list" : z;
    this.emit();
  }
  reviewFile(d: number) {
    const rv = this.st.review;
    const n = rv?.data?.files.length ?? 0;
    if (!rv || !n) return;
    rv.fi = clamp(rv.fi + d, 0, n - 1);
    rv.li = startLine(flatLines(rv.data!.files[rv.fi]));
    rv.anchor = null;
    this.emit();
  }
  /** ]c / [c: the first changed line of the next / previous hunk, on into the next / previous file. */
  reviewHunk(d: 1 | -1) {
    const rv = this.st.review;
    if (!rv?.data) return;
    const step = stepChange(rv.data.files, rv.fi, rv.li, d);
    if (!step) return this.say(d > 0 ? "last change" : "first change");
    rv.fi = step.fi;
    rv.li = step.li;
    if (step.crossed) this.say("file " + (step.fi + 1) + "/" + rv.data.files.length + " · " + rv.data.files[step.fi]!.path);
    else this.emit();
  }
  /** V: starts or ends the selection of a range of lines. */
  reviewVisual() {
    const rv = this.st.review;
    if (!rv?.data) return;
    rv.anchor = rv.anchor === null ? rv.li : null;
    this.emit();
  }
  startNote() {
    const rv = this.st.review;
    if (!rv?.data) return;
    const lines = this.reviewLines();
    if (rv.anchor !== null) {
      if (!rangeOf(lines, rv.anchor, rv.li)) return this.say("no code line in the selection", "err");
      return this.startCmd("note");
    }
    const at = noteLine(lines, rv.li);
    if (at === null) return this.say("put the cursor on a code line first", "err");
    rv.li = at; // a hunk header notes the hunk's first changed line
    this.startCmd("note");
  }
  private async addNote(text: string) {
    const rv = this.st.review;
    const lines = this.reviewLines();
    const l = lines[rv?.li ?? 0];
    const f = rv?.data?.files[rv.fi];
    if (!rv || !f || !l || !text.trim()) return;
    const range = rv.anchor !== null ? rangeOf(lines, rv.anchor, rv.li) : l.no !== null ? { start: l.no, end: l.no } : null;
    if (!range) return;
    const note: Note = { worktree: rv.worktree, file: f.path, start: range.start, end: range.end, text: text.trim() };
    const r = await this.call({ method: "add_note", params: { owner: rv.owner, ...note } });
    if (r === undefined) return;
    rv.anchor = null;
    delete this.notes[rv.owner];
    // Count what the server holds for this session, not just what this view knew.
    const all = await this.call<Note[]>({ method: "notes", params: { owner: rv.owner } });
    if (all) rv.notes = all.filter((x) => x.worktree === rv.worktree);
    else rv.notes = [...rv.notes, note];
    const total = all ? all.length : rv.notes.length;
    this.say("note added · " + total + " pending" + (total !== rv.notes.length ? " (" + rv.notes.length + " on this worktree)" : "") + " · ␣s sends", "ok");
    void this.refetch();
  }
  /** e: open the file at the cursor line in the editor (a tmux window); from a worktree row, its first changed file. */
  async editHere() {
    const st = this.st;
    const rv = st.review;
    let worktree: string, file: string, line: number;
    if (st.zone === "review" && rv?.data) {
      const f = rv.data.files[rv.fi];
      if (!f) return this.say("no file here", "err");
      worktree = rv.worktree; file = f.path; line = editorLine(this.reviewLines(), rv.li);
    } else {
      const t = this.reviewTarget();
      if (!t) return this.say("no worktree here", "err");
      const r = await this.call<Review>({ method: "review", params: { worktree: t.w.path, owner: t.owner } });
      if (!r) return;
      const files = Array.isArray(r.files) ? r.files : [];
      const f = files.find((x) => firstChange(flatLines(x)) !== null) ?? files[0];
      if (!f) return this.say("nothing changed in " + t.w.name, "err");
      const lines = flatLines(f);
      worktree = t.w.path; file = f.path; line = editorLine(lines, startLine(lines));
    }
    const a = await this.call({ method: "open_file", params: { worktree, file, line, client: null } });
    if (a !== undefined) this.say("opened " + file + ":" + line + " in the editor (tmux window)", "ok");
  }

  // ---- actions on the server -----------------------------------------------------------------------------------------------------------

  async sendNotes(sid: string, force: boolean) {
    if (!this.client) return;
    try {
      await this.client.request({ method: "send_notes", params: { session: sid, force } });
      this.say("notes sent", "ok");
      void this.refetch();
    } catch (e) {
      const m = (e as Error).message;
      if (!force && m.includes("session is")) this.confirm(m + ". Send anyway?", "Send anyway", () => { this.closeOv(); void this.sendNotes(sid, true); });
      else this.say(m, "err");
    }
  }
  doSend() {
    const s = this.curSession();
    if (!s) return this.say("no session here", "err");
    if (s.id.startsWith("pane:")) return this.say("this session has not reported yet", "err");
    void this.sendNotes(s.id, false);
  }
  doPR() {
    const t = this.reviewTarget();
    const p = t?.w.pr;
    if (!p) return this.say("no PR for " + (t?.w.branch ?? "this worktree") + " · gh pr create from the session", "err");
    this.say("opening #" + p.number + " in the browser", "ok");
    void openUrl(p.url).catch((e) => this.say(String(e), "err"));
  }
  async doClean() {
    const r = this.curRow();
    const st = this.st;
    let session: string | null = null, worktree: string | null = null;
    if (st.zone === "ov") { const x = this.ov()[st.ocur]; if (x?.vm) session = x.vm.id; else if (x?.w) worktree = x.w.path; }
    else if (r?.t === "idle") worktree = r.w.path;
    else if (r?.t === "hwt") worktree = r.wt.path;
    else { const s = this.curSession(); if (s && !s.id.startsWith("pane:")) session = s.id; }
    if (!session && !worktree) return this.say("nothing to clean up here", "err");
    const plan = await this.call<CleanupPlan>({ method: "cleanup_plan", params: { session, worktree } });
    if (!plan) return;
    if (plan.nothing) return this.say(plan.nothing);
    st.ov = { kind: "clean", plan, session, sel: plan.items.map((i) => i.removable), close: plan.can_close_session, i: 0 };
    st.mode = "CLEAN";
    this.emit();
  }
  /** :clean landed: every worktree the server says has landed (C-11), in one list. One repo plan per repo with a landed worktree. */
  async cleanLanded() {
    const st = this.st;
    const d = this.data();
    // landed worktrees by repo root, and the session that owns each (so it is closed first)
    const byRepo = new Map<string, Set<string>>();
    const ownerOf = new Map<string, { session: string; canClose: boolean }>();
    const add = (root: string | null, path: string) => { if (root) (byRepo.get(root) ?? byRepo.set(root, new Set()).get(root)!).add(path); };
    for (const v of d.vms) {
      if (!v.own.landed || v.id.startsWith("pane:")) continue;
      add(v.repoArg, v.own.path);
      ownerOf.set(v.own.path, { session: v.id, canClose: !!v.s.pane || !!v.s.background });
    }
    for (const i of d.idle) if (i.w.landed) add(i.repoArg, i.w.path);
    if (!byRepo.size) return this.say("nothing has landed", "err");
    this.say("planning the clean-up of " + byRepo.size + (byRepo.size === 1 ? " repo" : " repos") + " …");
    const roots = [...byRepo.keys()];
    const plans = await Promise.all(roots.map((repo) => this.call<CleanupPlan>({ method: "cleanup_plan", params: { session: null, worktree: null, repo } })));
    const items: CleanupPlan["items"] = [];
    const owners: CleanOwner[] = [];
    const have = new Set<string>();
    for (const plan of plans) {
      for (const it of plan?.items ?? []) { // non-removable ones stay, with their reasons
        if (have.has(it.worktree)) continue;
        have.add(it.worktree);
        items.push(it);
        const o = ownerOf.get(it.worktree);
        owners.push({ session: o?.session ?? null, canClose: !!o?.canClose });
      }
    }
    if (!items.length) return this.say("nothing to clean up");
    st.msg = null;
    const canClose = owners.some((o) => o.canClose);
    st.ov = { kind: "clean", plan: { items, can_close_session: canClose, nothing: null }, session: null, sel: items.map((i) => i.removable), close: canClose, i: 0, owners };
    st.mode = "CLEAN";
    this.emit();
  }
  private async runClean(o: Extract<Overlay, { kind: "clean" }>) {
    this.closeOv();
    if (o.owners) {
      // by owner: each session's worktrees together, closing the session first when asked
      const groups = new Map<string, { session: string | null; canClose: boolean; worktrees: string[] }>();
      o.plan.items.forEach((it, i) => {
        if (!o.sel[i]) return;
        const ow = o.owners![i]!;
        const key = ow.session ?? "wt:" + it.worktree;
        const g = groups.get(key) ?? { session: ow.session, canClose: ow.canClose, worktrees: [] };
        g.worktrees.push(it.worktree);
        groups.set(key, g);
      });
      let n = 0;
      const msgs: string[] = [];
      for (const g of groups.values()) {
        const a = await this.call<{ removed?: number; message?: string }>({ method: "cleanup_run", params: { session: g.session, worktrees: g.worktrees, close_session: o.close && !!g.session && g.canClose } });
        if (a !== undefined) {
          n += typeof a.removed === "number" ? a.removed : 0;
          if (a.message) msgs.push(a.message);
        }
      }
      this.say(msgs.length ? msgs.join(" · ") : "cleaned up " + n + " landed worktree" + (n === 1 ? "" : "s"), n ? "ok" : "err");
      void this.refetch();
      return;
    }
    const worktrees = o.plan.items.filter((_, i) => o.sel[i]).map((i) => i.worktree);
    const close = o.close && !!o.session && o.plan.can_close_session;
    const a = await this.call({ method: "cleanup_run", params: { session: o.session, worktrees, close_session: close } });
    if (a !== undefined) this.say(summarize(a, "cleaned up"), "ok");
    void this.refetch();
  }

  /** gy / gn: answer a permission prompt through `keys`; only for a recognised prompt of Claude Code. */
  answer(yes: boolean) {
    const s = this.curSession();
    if (!s || s.s.state !== "input") return this.say("this session is not waiting", "err");
    const d = (s.s.detail ?? "").trim();
    if (!s.s.pane || s.s.harness !== "claude" || !isPermissionPrompt(d)) {
      return this.say("not a permission prompt I know (" + (d || "no detail") + ") · ⏎ opens " + s.name + " to answer it yourself", "err");
    }
    // Only answer what is on screen: otherwise show the session first, so the prompt can be read before it is answered.
    const st = this.st;
    const shown = st.view === "focus" && (!st.review || st.rvterm) && (st.sel === s.id || (st.split !== null && st.split2 === s.id));
    if (!shown) {
      this.toRow("session:" + s.id);
      return this.say(s.name + ": " + d + " · " + (yes ? "gy" : "gn") + " again to answer", "ok");
    }
    const data = yes ? KEYS.yes : KEYS.no;
    void this.call({ method: "keys", params: { pane: s.s.pane, data: textToBase64(data) } }).then((r) => {
      if (r !== undefined) this.say((yes ? "sent 1 (yes)" : "sent Esc (no)") + " → " + s.name + ": " + d, "ok");
    });
  }

  newWorktree(branch: string, repoArg: string | undefined, harness: string | null) {
    const snap = this.snap;
    if (!snap) return this.say("not connected", "err");
    const resolve = (name: string | undefined): string | null => {
      if (name) { const r = snap.repos.find((x) => x.name === name || x.root === name) ?? snap.repos.find((x) => x.name.startsWith(name)); return r ? (r.root ?? r.name) : null; }
      return this.contextRepo() ?? (snap.repos.length === 1 ? (snap.repos[0]!.root ?? snap.repos[0]!.name) : null);
    };
    if (repoArg && !resolve(repoArg)) return this.say("no repo: " + repoArg, "err");
    const repo = resolve(repoArg);
    if (!repo) {
      // ambiguous: ask
      const repos = snap.repos.filter((r) => r.root);
      if (!repos.length) return this.say("no repo to create a worktree in", "err");
      return this.pick("Repo for " + branch, repos.map((r) => ({ label: r.name, hint: r.root ?? "" })), (i) => { this.closeOv(); this.createWorktree(branch, repos[i]!.root!, harness); });
    }
    this.createWorktree(branch, repo, harness);
  }
  private contextRepo(): string | null {
    if (this.repoHint) return this.repoHint;
    const r = this.curRow();
    const s = this.curSession();
    if (this.st.zone === "list" && r) {
      if (r.t === "group" && r.g.repoArg) return r.g.repoArg;
      if (r.t === "idle") return r.repo;
      if (r.t === "hrepo") return r.root;
      if (r.t === "hwt") return r.root;
    }
    return s?.repoArg ?? null;
  }
  private createWorktree(branch: string, repo: string, harness: string | null) {
    this.say("creating " + branch + " in " + repo.split("/").pop() + " …");
    void this.call<{ pane?: string } | null>({ method: "new_worktree", params: { repo, branch, harness, client: null } }).then((a) => {
      void this.refetch();
      if (a === undefined) return;
      this.say("created " + branch, "ok");
      if (a?.pane) this.showNewPane(a.pane, branch);
    });
  }
  /** A pane we just started, before the server reports a session in it. */
  private showNewPane(pane: string, label: string) {
    const x: Session = {
      id: "pane:" + pane, harness: this.snap?.default_harness ?? "claude", state: "working", title: label, since: nowS(), cwd: "", pane,
      background: false, repo: null, worktrees: [], expanded: false, detail: "", last_prompt: "", branch: label,
    };
    this.extras = [...this.extras.filter((e) => e.pane !== pane), x];
    this.emit();
    this.toRow("session:" + x.id);
    this.openSession(this.vm(x.id), true);
  }

  startWorktree(path: string, harness: string | null) {
    void this.call({ method: "start", params: { worktree: path, harness, new_conversation: harness !== null, client: null } }).then((a) => {
      if (a !== undefined) this.say(summarize(a, "started"), "ok");
      void this.refetch();
    });
  }
  private worktreeHere(): { path: string; name: string } | null {
    const r = this.curRow();
    if (this.st.zone === "ov") { const x = this.ov()[this.st.ocur]; return x?.w ? { path: x.w.path, name: x.w.name } : null; }
    if (r?.t === "idle") return { path: r.w.path, name: r.w.name };
    if (r?.t === "hwt") return { path: r.wt.path, name: r.wt.name };
    return null;
  }

  // ---- command line, search, modes ----------------------------------------------------------------------------------------------------------

  startCmd(pfx: Prefix, text = "") {
    const st = this.st;
    st.cmd = startCmdState(pfx, text);
    st.mode = pfx === "/" ? "SEARCH" : "COMMAND";
    if (pfx === "/") st.search.origin = st.zone === "ov" ? st.ocur : st.cur;
    this.emit();
  }
  private endCmd(keepHint = false) { this.st.cmd = null; this.st.mode = "NORMAL"; if (!keepHint) this.repoHint = null; this.emit(); }

  cmdKey(t: string) {
    const st = this.st;
    const c = st.cmd!;
    if (t === "Esc" || t === "C-c") {
      if (c.pfx === "/") { st.search.q = ""; if (st.zone === "ov") st.ocur = Number(st.search.origin ?? 0); else if (typeof st.search.origin === "string") st.cur = st.search.origin; }
      return this.endCmd();
    }
    if (t === "CR") {
      const txt = c.text;
      if (c.pfx === ":") { if (txt.trim()) st.hist = [txt, ...st.hist.filter((h) => h !== txt)].slice(0, 50); this.endCmd(true); this.runCmd(txt); this.repoHint = null; }
      else if (c.pfx === "/") { st.search.q = txt; this.endCmd(); if (txt) this.say("/" + txt); }
      else { this.endCmd(); void this.addNote(txt); }
      return;
    }
    const r = editKey(c, t, this.ctx(), st.hist);
    if (r.exit) return this.endCmd();
    st.cmd = r.c;
    if (c.pfx === "/") this.incSearch(r.c.text);
    this.emit();
  }

  runCmd(line: string) {
    const p = parseLine(line);
    if (!p.word) return;
    if (!p.cmd) return this.say("not an slipway command: " + p.word, "err");
    const a = p.args;
    const st = this.st;
    switch (p.cmd.name) {
      case "new": return a[0] ? this.newWorktree(a[0], a[1], a[2] ?? null) : this.startCmd(":", "new ");
      case "review": return this.doReview();
      case "clean": return a[0] === "landed" ? void this.cleanLanded() : void this.doClean();
      case "send": return this.doSend();
      case "pr": return this.doPR();
      case "copynotes": return void this.copyNotes();
      case "start": {
        const w = this.worktreeHere();
        if (!w) return this.say("put the cursor on an idle worktree first", "err");
        const harness = a[0] === "new" ? (a[1] ?? this.snap?.default_harness ?? "claude") : (a[0] ?? null);
        return this.startWorktree(w.path, harness);
      }
      case "side": {
        const t = this.reviewTarget();
        if (!t) return this.say("no worktree here", "err");
        return void this.call({ method: "side_by_side", params: { worktree: t.w.path, client: null } }).then((r) => { if (r !== undefined) this.say("opened side by side in tmux", "ok"); });
      }
      case "section": return void this.section(a[0]);
      case "section-rename":
        if (a.length < 2) return this.say("usage: :section-rename <from> <to>", "err");
        return void this.call({ method: "section_rename", params: { from: a[0]!, to: a[1]! } }).then(() => this.refetch());
      case "section-delete":
        if (!a[0]) return this.say("usage: :section-delete <name>", "err");
        return this.confirm('Delete section "' + a[0] + '"? Its sessions go back to their repos.', "Delete", () => { this.closeOv(); void this.call({ method: "section_delete", params: { name: a[0]! } }).then(() => this.refetch()); });
      case "sort": {
        const k = a[0] ?? "state";
        if (!SORTS.includes(k)) return this.say("sort: " + SORTS.join(", "), "err");
        const lm: Partial<Record<string, SortMode>> = { state: "default", repo: "branch", time: "time", name: "name", branch: "branch", pr: "pr", changes: "changes" };
        if (lm[k]) st.lsort = lm[k]!;
        const ok: OvSortKey = k === "time" ? "since" : k === "changes" ? "ch" : (k as OvSortKey);
        st.osort = [ok, OV_FIRST_DIR[ok] ?? 1];
        this.say("sort " + k, "ok");
        return;
      }
      case "filter": {
        const f = (a[0] ?? "all") as OvFilter;
        if (!OV_FILTERS.includes(f) || !FILTERS.includes(f)) return this.say("filter: " + OV_FILTERS.join(", "), "err");
        st.ofilter = f; st.ocur = 0;
        return this.say("filter " + f, "ok");
      }
      case "group": st.group = a[0] === "repo" ? "repo" : "attention"; saveStr("slipway.group", st.group); return this.say("grouped by " + st.group, "ok");
      case "colorscheme": {
        if (!a[0]) return this.openThemePicker();
        const pref = parsePref(a[0]);
        if (pref === AUTO && a[0].toLowerCase() !== AUTO) return this.say("unknown colorscheme: " + a[0], "err");
        this.setTheme(pref);
        return this.say("colorscheme " + (pref === AUTO ? "auto → " + THEMES[this.themeName()]!.label : THEMES[pref]!.label), "ok");
      }
      case "split": return this.doSplit("s", a[0]);
      case "vsplit": return this.doSplit("v", a[0]);
      case "only": return this.closeSplit();
      case "close": return this.closeTab();
      case "quit": return this.say("close the window to quit · sessions keep running", "ok");
      case "go": {
        const d = this.data().vms;
        const s = d.find((x) => x.name === a[0]) ?? d.find((x) => a[0] && x.name.toLowerCase().startsWith(a[0].toLowerCase()));
        if (!s) return this.say("no session: " + (a[0] ?? ""), "err");
        return this.toRow("session:" + s.id);
      }
      case "mark": return this.setMarkHere(a[0] ?? "");
      case "overview": return this.toggleOv();
      case "fit": {
        st.fit = a[0] ? a[0] !== "off" : !st.fit;
        saveStr("slipway.fit", st.fit ? "1" : "0");
        return this.say(st.fit ? "panes fit the window" : "panes keep their size, the font scales", "ok");
      }
      case "refresh": return void this.call({ method: "refresh" }).then(() => this.refetch());
      case "connect": return this.openSettings();
      case "all": return this.showAll();
      case "help": return this.openHelp();
    }
  }

  private async copyNotes() {
    const t = this.reviewTarget();
    if (!t) return this.say("no worktree here", "err");
    const v = await this.call<unknown>({ method: "notes_message", params: { owner: t.owner, worktree: t.w.path } });
    const text = summarize(v, "");
    if (!text) return this.say("no notes on this worktree", "err");
    try { await navigator.clipboard.writeText(text); this.say("notes copied", "ok"); } catch (e) { this.say("cannot copy: " + String(e), "err"); }
  }

  private async section(name: string | undefined) {
    const s = this.curSession();
    if (!name) return this.say("usage: :section <name>  (- removes)", "err");
    if (!s || s.id.startsWith("pane:")) return this.say("no session here", "err");
    const prev = s.section;
    const move = (section: string | null) => this.call({ method: "section_move", params: { session: s.id, section } });
    if (name === "-") {
      if (!prev) return this.say(s.name + " is in no section", "err");
    } else if (!this.snap?.sections.some((x) => x.name === name)) {
      if ((await this.call({ method: "section_new", params: { name } })) === undefined) return;
    }
    if ((await move(name === "-" ? null : name)) === undefined) return;
    this.undo.push({ label: "section move", f: async () => { await this.call({ method: "section_move", params: { session: s.id, section: prev } }); await this.refetch(); } });
    this.say(name === "-" ? s.name + " back to its group" : s.name + " → section " + name + "  (u undoes)", "ok");
    await this.refetch();
  }
  doUndo() {
    const u = this.undo.pop();
    if (!u) return this.say("nothing to undo", "err");
    void u.f().then(() => this.say("undid " + u.label, "ok"));
  }

  showAll() {
    void this.serverFold("all", false).then(() => this.toRow("all"));
  }

  toggleOv() {
    const st = this.st;
    if (st.view === "overview") { st.view = "focus"; st.zone = "list"; }
    else { st.view = "overview"; st.zone = "ov"; st.review = null; st.rvterm = false; st.mode = "NORMAL"; }
    this.emit();
  }
  openOvRow() {
    const x = this.ov()[this.st.ocur];
    if (!x) return;
    if (x.vm) { this.st.view = "focus"; this.toRow("session:" + x.id); this.openSession(x.vm, true); }
    else if (x.w) { this.say("continuing " + x.name + " in the background", "ok"); this.startWorktree(x.w.path, null); }
  }
  sortOvBy(k: OvSortKey) {
    const st = this.st;
    st.osort = st.osort[0] === k ? [k, st.osort[1] === 1 ? -1 : 1] : [k, OV_FIRST_DIR[k] ?? 1];
    this.emit();
  }

  // ---- key handling ---------------------------------------------------------------------------------------------------------------------------

  /** Window-level keydown (not for INSERT keys that xterm gets). Returns true when the key was handled. */
  handleKey(t: string, e: { ctrlKey?: boolean; key: string }): boolean {
    const st = this.st;
    if (t === "M-k") { if (!st.ov) this.openFind(); return true; }
    if (t.startsWith("M-")) return false;
    if (st.ov) { this.ovKey(t); return true; }
    if (st.cmd) { this.cmdKey(t); return true; }
    if (st.mode === "INSERT") return this.insertKey(t, e);
    this.normalKey(t);
    return true;
  }

  /** The keys INSERT mode keeps for itself: ⌃q goes back to the list, ⌃[ and ⌃\ ⌃n leave INSERT but stay in the terminal. Everything else is the session's. */
  insertKey(t: string, e: { ctrlKey?: boolean; key: string }): boolean {
    const st = this.st;
    if (st.insEsc) { st.insEsc = false; if (t === "C-n") { this.leaveInsert(); return true; } }
    if (t === "C-q") { this.backToList(); return true; }
    if (e.ctrlKey && e.key === "[") { this.leaveInsert(); return true; }
    if (t === "C-\\") { st.insEsc = true; return true; }
    return false;
  }

  /** A key pressed inside a terminal (xterm): true when the app keeps it. */
  termKey(e: KeyboardEvent): boolean {
    const t = tokenOf(e);
    if (t === null) return false;
    if (t === "M-k") { if (!this.st.ov) this.openFind(); return true; }
    return this.st.mode === "INSERT" ? this.insertKey(t, e) : false;
  }

  private normalKey(t: string) {
    const st = this.st;
    clearTimeout(this.wkTimer);
    if (st.wk) st.wk = null;
    if (t === "Esc") { st.pend = fresh(); st.search.q = ""; st.msg = null; if (st.review) st.review.anchor = null; this.emit(); return; }
    const r = feed(st.pend, t, st.zone);
    st.pend = r.p;
    if (r.type === "run") {
      if (r.def.rep) st.last = { def: r.def, n: r.count, a: r.arg };
      this.run(r.def, r.count, r.arg);
    } else if (r.type === "pending" && r.p.keys.length) {
      this.wkTimer = setTimeout(() => { st.wk = whichKey(st.pend, st.zone); this.emit(); }, 250);
    }
    this.emit();
  }

  private run(d: Def, n: number | null, a: string) {
    try { this.act(d.id, n, a); } catch (e) { this.say("error: " + (e as Error).message, "err"); }
  }

  private act(id: string, n: number | null, a: string): void {
    const st = this.st;
    switch (id) {
      case "down": return this.vmove(n ?? 1);
      case "up": return this.vmove(-(n ?? 1));
      case "halfdown": return this.vmove(6);
      case "halfup": return this.vmove(-6);
      case "first": return this.vgoto(n ? n - 1 : 0);
      case "last": return this.vgoto(n ? n - 1 : null);
      case "left": return this.focusDir(-1);
      case "right": return this.focusDir(1);
      case "nextpane": return this.nextPane();
      case "split_s": return this.doSplit("s");
      case "split_v": return this.doSplit("v");
      case "close_split": return this.closeSplit();
      case "only":
        if (st.review) { st.rvterm = false; if (st.mode === "INSERT") st.mode = "NORMAL"; st.zone = "review"; return this.emit(); }
        st.split = null; st.split2 = null; st.inspOn = false; st.zone = "term"; return this.emit();
      case "insert": return this.goInsert();
      case "cr_list": return this.openRow();
      case "cr_term": return this.enterInsert();
      case "cr_insp": return this.doReview();
      case "cr_ov": return this.openOvRow();
      case "cmd": return this.startCmd(":");
      case "search": return this.startCmd("/");
      case "next_match": return this.searchNext(1);
      case "prev_match": return this.searchNext(-1);
      case "help": return this.openHelp();
      case "zo": return this.fold("o");
      case "zc": return this.fold("c");
      case "za": return this.fold("a");
      case "zR": return this.foldAll(true);
      case "zM": return this.foldAll(false);
      case "next_input": return this.nextState("input", 1);
      case "prev_input": return this.nextState("input", -1);
      case "next_done": return this.nextState("done", 1);
      case "prev_done": return this.nextState("done", -1);
      case "next_pr": return this.nextPr(1);
      case "prev_pr": return this.nextPr(-1);
      case "next_landed": return this.nextLanded(1);
      case "prev_landed": return this.nextLanded(-1);
      case "edit": return void this.editHere();
      case "rv_visual": return this.reviewVisual();
      case "rv_reload": return this.reloadReview();
      case "mark": return this.setMarkHere(a);
      case "goto_mark": return this.gotoMark(a);
      case "jump_back": if (!st.prev) return this.say("no previous position", "err"); return this.toRow(st.prev);
      case "tab_next": return n ? this.tabGo(n - 1) : this.tabNext(1);
      case "tab_prev": return this.tabNext(-1);
      case "yes": return this.answer(true);
      case "no": return this.answer(false);
      case "refresh": return this.runCmd("refresh");
      case "repeat": if (!st.last) return this.say("nothing to repeat", "err"); return this.act(st.last.def.id, st.last.n, st.last.a);
      case "undo": return this.doUndo();
      case "ov_sort": { const i = OV_SORTS.indexOf(st.osort[0]); const k = OV_SORTS[(i + 1) % OV_SORTS.length]!; st.osort = [k, OV_FIRST_DIR[k] ?? 1]; return; }
      case "ov_filter": st.ofilter = OV_FILTERS[(OV_FILTERS.indexOf(st.ofilter) + 1) % OV_FILTERS.length]!; st.ocur = 0; return;
      case "ov_back": return this.toggleOv();
      case "rv_next_file": return this.reviewFile(1);
      case "rv_prev_file": return this.reviewFile(-1);
      case "rv_next_hunk": return this.reviewHunk(1);
      case "rv_prev_hunk": return this.reviewHunk(-1);
      case "rv_note": return this.startNote();
      case "rv_close": return this.closeReview();
      case "find": return this.openFind();
      case "new": return this.startCmd(":", "new ");
      case "review": return this.doReview();
      case "send": return this.doSend();
      case "clean": return void this.doClean();
      case "pr": return this.doPR();
      case "overview": return this.toggleOv();
      case "colorscheme": return this.openThemePicker();
      case "group": st.group = st.group === "attention" ? "repo" : "attention"; saveStr("slipway.group", st.group); return this.say("grouped by " + st.group, "ok");
      case "inspector": st.inspOn = !st.inspOn; saveStr("slipway.insp", st.inspOn ? "1" : "0"); if (!st.inspOn && st.zone === "insp") st.zone = "term"; return this.emit();
      case "close_tab": return this.closeTab();
      case "all": return this.showAll();
    }
  }

  /** ⏎ in the list. */
  openRow() {
    const r = this.curRow();
    if (!r) return;
    switch (r.t) {
      case "group": return this.fold("a");
      case "session": return this.openSession(r.vm, true);
      case "wt": return this.doReview({ w: r.w, owner: r.vm.id, sid: r.vm.id });
      case "idle": this.say("continuing " + r.w.name + " in the background", "ok"); return this.startWorktree(r.w.path, null);
      case "hrepo": case "hwt": return this.fold("a");
      case "conv": {
        if (r.conv.live) { const s = this.data().vms.find((v) => v.id === r.conv.id); if (s) return this.openSession(s, true); return this.say("that session has no row here", "err"); }
        return void this.call<{ pane?: string } | null>({ method: "resume", params: { harness: r.conv.harness, id: r.conv.id, cwd: r.cwd, client: null } }).then((a) => {
          void this.refetch();
          if (a?.pane) this.showNewPane(a.pane, r.conv.title);
        });
      }
      case "older": return;
    }
  }

  ovKey(t: string) {
    const st = this.st;
    const o = st.ov!;
    const mv = (down: boolean) => (down ? 1 : -1);
    const isDown = t === "j" || t === "Down" || t === "C-n", isUp = t === "k" || t === "Up" || t === "C-p";
    switch (o.kind) {
      case "help": if (t === "Esc" || t === "q" || t === "?") this.closeOv(); else if (isDown || isUp) { document.querySelector(".helpg")?.scrollBy(0, 60 * mv(isDown)); } return;
      case "settings": if (t === "Esc") this.closeOv(); return;
      case "confirm": if (t === "y" || t === "CR") { const f = o.onYes; f(); } else if (t === "n" || t === "Esc" || t === "q") this.closeOv(); return;
      case "clean": {
        if (t === "Esc" || t === "q") return this.closeOv();
        if (isDown) o.i = Math.min(o.i + 1, o.plan.items.length - 1);
        else if (isUp) o.i = Math.max(o.i - 1, 0);
        else if (t === "Space") { if (o.plan.items[o.i]?.removable) o.sel[o.i] = !o.sel[o.i]; }
        else if (t === "c") { if (o.plan.can_close_session && (o.session || o.owners)) o.close = !o.close; }
        else if (t === "CR") { void this.runClean(o); return; }
        return this.emit();
      }
      case "pick": {
        if (t === "Esc" || t === "q") return this.closeOv(true);
        if (isDown) o.i = Math.min(o.i + 1, o.items.length - 1);
        else if (isUp) o.i = Math.max(o.i - 1, 0);
        else if (t === "CR") { o.onPick(o.i); return; }
        return this.emit();
      }
      case "theme": {
        if (t === "Esc") return this.closeOv(true);
        const items = themeItems();
        if (isDown) o.i = Math.min(o.i + 1, items.length - 1);
        else if (isUp) o.i = Math.max(o.i - 1, 0);
        else if (t === "CR") { const pick = items[o.i]!; st.ov = null; st.mode = "NORMAL"; this.setTheme(pick); this.say("colorscheme " + (pick === AUTO ? "auto → " + THEMES[this.themeName()]!.label : THEMES[pick]!.label), "ok"); return; }
        this.applyPalette(items[o.i]!);
        return this.emit();
      }
      case "find": {
        if (t === "Esc") return this.closeOv(true);
        const items = this.findItems(o.q);
        if (t === "C-n" || t === "Down") o.i = Math.min(o.i + 1, items.length - 1);
        else if (t === "C-p" || t === "Up") o.i = Math.max(o.i - 1, 0);
        else if (t === "CR" || t === "S-CR") { const it = items[o.i]; st.ov = null; st.mode = "NORMAL"; this.emit(); (t === "S-CR" && it?.alt ? it.alt : it?.run)?.call(it); return; }
        else if (t === "BS") { o.q = o.q.slice(0, -1); o.i = 0; }
        else if (t === "C-u") { o.q = ""; o.i = 0; }
        else if (t === "Space") { o.q += " "; o.i = 0; }
        else if (t.length === 1) { o.q += t; o.i = 0; }
        return this.emit();
      }
    }
  }
}

export const themeItems = (): string[] => [AUTO, ...THEME_NAMES];

function loadStr(k: string): string | null { try { return localStorage.getItem(k); } catch { return null; } }
function saveStr(k: string, v: string) { try { localStorage.setItem(k, v); } catch { /* private mode */ } }

/** The session an alternate-file key ('' / st.prev) points at: "session:<id>" or "wt:<id>:<path>". */
function idOfKey(k: string | null): string | null {
  if (!k) return null;
  if (k.startsWith("session:")) return k.slice(8);
  if (k.startsWith("wt:")) return k.split(":")[1] ?? null;
  return null;
}

const prWords = (w: Worktree): string => (w.pr ? " #" + w.pr.number + " " + (PR_SHORT[w.pr.kind] ?? w.pr.kind) : "");
