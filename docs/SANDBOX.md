# slipway: sessions in a Docker sandbox

**Status: draft for review. Nothing here is built.** `spec/SPEC.md` says what
slipway does; this says what sandboxes add. Once built, the requirements move
into `spec/SPEC.md` and this file goes.

Ids: `SBX-n` requirement, `Q-n` open question. *Sandbox*: a Docker container
a session runs in. *Host*: the machine the slipway server runs on (a remote box
you attach to over SSH, A-4, or your Mac).

## 1. Goal

A session can optionally run inside a container on the host, so the agent can
run freely (no permission prompts) without being able to touch anything but
its own worktree. Everything slipway does today keeps working for sandboxed
sessions: states, touched worktrees, the live view, review, notes, cleanup.
Sessions without a sandbox are unchanged; sandboxes are off unless you ask.

Not in this draft: microVMs (Firecracker, Apple containers), Kubernetes,
sandboxes for idle worktrees, Windows hosts.

## 2. How it fits together

```
host (slipway serve)                          container (one per worktree)
─────────────────                          ──────────────────────────────
tmux pane ── docker exec -it ctr ──────────▶ claude --dangerously-skip-permissions
                                             │  hooks: slipway hook claude
worktree  ◀── bind mount, same path ────────▶ /home/…/repo.branch  (read-write)
repo .git ◀── bind mount, same path ────────▶ (worktree metadata, see SBX-12)
facts dir ◀── bind mount ───────────────────▶ $SLIPWAY_STATE_DIR (reports go here)
slipway     ◀── bind mount, read-only ────────▶ /opt/slipway/bin/slipway (Linux build)
secrets   ── env from a 0600 file ──────────▶ CLAUDE_CODE_OAUTH_TOKEN, …
```

The pane still lives in the host's tmux; it runs `docker exec` into the
container. So the live view (VW-*), streaming (ST-*), notes (R-7) and jumping
need no changes: they talk to a tmux pane, as now.

## 3. Choosing a sandbox

- SBX-1 A *sandbox profile* says how to run: image, mounts, network policy,
  limits, secrets, and how the harness is started inside. Profiles live on the
  host in `~/.config/slipway/sandboxes.toml`; a repo can add or override one in
  `.slipway/sandbox.toml` (checked in, no secrets allowed there).
- SBX-2 `n` / `N` (new worktree) and `c` / `C` (start) ask "sandbox?" when
  at least one profile exists: *none* or a profile name. A repo's
  `default = "<profile>"` preselects it; *none* is always offered. With no
  profiles, nothing asks and nothing changes.
- SBX-3 The choice is the worktree's: later `c` (continue) and resume (J-5) in
  that worktree use the same sandbox, until `:sandbox none` / `:sandbox <name>`.
- SBX-4 Starting a sandboxed session in a worktree another unsandboxed live
  session uses asks first (they would share files but not rules).

## 4. The container

- SBX-10 One container per worktree, named `slipway-<repo>-<branch>-<6 hex>`,
  labelled `slipway.worktree=<path>`, `slipway.profile=<name>`. Created on the
  first sandboxed start, reused by later sessions in that worktree, stopped
  (not removed) when its last session ends, removed by `X` with the worktree.
- SBX-11 The worktree is bind-mounted read-write **at the same absolute path**,
  so paths in facts, review and notes are the same on both sides.
- SBX-12 A linked worktree needs its repo's git directory: the main
  checkout's `.git` is mounted at the same path, read-write (commits write
  objects there). The main checkout's files are not mounted.
- SBX-13 Nothing else of the host is visible: no home directory, no SSH agent,
  no Docker socket, no other worktrees. Extra mounts only from the profile
  (`mounts = [{ host, path, ro }]`), never `/`, `~`, `~/.ssh` or the Docker socket.
- SBX-14 Runs as a non-root user with the host user's uid/gid, so files it
  writes are yours. `--cap-drop ALL`, `no-new-privileges`, read-only root
  filesystem with a writable `/tmp` and home volume per container.
- SBX-15 Limits from the profile: `cpus`, `memory`, `pids` (defaults 2, 4g, 512).
- SBX-16 Network policy per profile: `none` (no network: harness can't reach
  its API, so only for tools that don't need it), `allowlist` (default: the
  harness's API hosts plus profile entries such as `registry.npmjs.org`,
  `github.com`; enforced by a firewall in the container at start, as
  Anthropic's reference devcontainer does), or `open`.

## 5. Setting it up ("set everything up")

- SBX-20 Image per profile: a ready image (`image = "…"`), or a Dockerfile
  (`build = ".slipway/sandbox/Dockerfile"`), or a `devcontainer.json` the repo
  already has (`devcontainer = true`: image/build, features, postCreate). slipway
  builds on first use and tags `slipway-sbx-<profile>:<hash of inputs>`.
- SBX-21 slipway ships a base image recipe per harness (Debian slim, git, the
  harness, ripgrep, the firewall script): `slipway sandbox init <profile>`
  writes a starting Dockerfile and profile to edit.
- SBX-22 `setup` commands in the profile run once per new container, in the
  worktree, before the harness starts (e.g. `bun install`, `dotnet restore`).
  Their output goes to the pane, so you see it in the live view.
- SBX-23 `slipway sandbox build|ls|rm|prune` manage images and containers;
  `slipway sandbox shell <worktree>` opens a shell in a worktree's container in a
  new tmux window (from the UI: `:sandbox shell`).

## 6. Secrets

- SBX-30 The harness logs in with a long-lived token: Claude
  `CLAUDE_CODE_OAUTH_TOKEN` (from `claude setup-token`), Pi's provider keys.
  Stored on the host in `~/.config/slipway/secrets.env` (0600), passed as env
  to the container, never written into images, logs or facts.
- SBX-31 No git push credentials by default: a sandboxed agent commits; you
  push from the host (review first). A profile may opt in to a scoped token.
- SBX-32 `slipway sandbox secrets` checks the file exists, is 0600, and has
  what each profile's harness needs; the UI warns once (P-5) instead of
  failing on every start.

## 7. Reporting from inside

- SBX-40 Hooks inside run `slipway hook claude` from the mounted Linux binary,
  writing into the mounted facts dir: states, titles and touched worktrees
  (V2-*) work as today. The container's Claude settings get the hooks from
  the image (`slipway sandbox init` sets them up).
- SBX-41 Session files of sandboxed sessions carry `sandbox: { container,
  profile }`. Liveness is "container running and the session's process in
  it", not a host pid (container pids mean nothing on the host).
- SBX-42 Touched worktrees can only be the mounted ones; that is the point.
- SBX-43 The server needs a Linux build of slipway for the container's
  architecture (`slipway sandbox build` cross-builds or downloads it; Q-3).

## 8. Running freely

- SBX-50 Inside a sandbox the harness starts without permission prompts by
  default (`claude --dangerously-skip-permissions`, Pi as is). A profile can
  turn that off (`free = false`).
- SBX-51 `gy`/`gn` and "needs you" still work for what remains (questions,
  plan approval).

## 9. What you see

- SBX-60 Sandboxed sessions and worktrees carry a sandbox mark (icon) and the
  profile name; the inspector shows container, image, network policy, limits,
  uptime, CPU/memory now (`docker stats --no-stream`, polled only while shown).
- SBX-61 Commands: `:sandbox <profile>|none`, `:sandbox shell`,
  `:sandbox restart`, `:sandbox logs`; leader `␣b` (box) for the sandbox menu.
- SBX-62 `X` lists the container with the worktree ("removes container
  slipway-…"), and refuses to remove a worktree whose container still runs a
  session (CL-4 applies to the container).
- SBX-63 `slipway stats` (P-4) adds docker calls; containers are listed with
  one `docker ps --filter label=slipway.worktree` per poll, not one call each.

## 10. Protocol and model

- `Call::NewWorktree` and `Call::Start` get `sandbox: Option<String>`
  (profile; None = the worktree's choice, else none).
- New calls: `SandboxSet { worktree, profile: Option<String> }`,
  `SandboxShell { worktree, client }`, `SandboxRestart { worktree }`,
  `SandboxLogs { worktree }`.
- `Snapshot.sandbox_profiles: Vec<{ name, harnesses, network, source }>`.
- `Session.sandbox` and `Worktree.sandbox: Option<{ profile, container,
  state: running|stopped|building|failed, image, network }>`.

## 11. Done when

1. A new worktree started with a profile runs Claude in a container; its
   live view, states, title, touched worktree (only its own), review, notes,
   `s` and `X` work as for an unsandboxed one. Tested with a fake harness
   (no API) in CI-like isolation, and once with real Claude.
2. Inside, the agent can't read `~/.ssh`, another worktree or the Docker
   socket, and with `allowlist` can't reach an unlisted host (tests).
3. Files the agent writes belong to the host user.
4. Without profiles, nothing in slipway changes (all existing cases pass).
5. The large-setup scale (P-1) holds: one `docker ps` per poll.

## 12. Open questions

| | Question | Proposal |
|---|---|---|
| Q-1 | Which remote host runs sandboxed sessions: buildbox, a new box, or the Mac too? | Any host with Docker; the Mac works the same (Docker Desktop) |
| Q-2 | One container per worktree, or per session? | Per worktree: setup runs once, sessions in it share it |
| Q-3 | Linux slipway binary inside: cross-build in CI, or build in a container on first use? | Build in a container on first use, cached |
| Q-4 | Default network policy? | `allowlist` with the harness's API hosts |
| Q-5 | Reuse devcontainer.json when a repo has one? | Yes, as an image source only (not VS Code's whole lifecycle) |
| Q-6 | Should a sandboxed agent ever push? | No by default; opt-in scoped token per profile |

## 13. Notes from the mockup (`gui/docs/mockup-sandbox.html`)

Points the mockup ran into that the spec should settle before building:

- SBX-3: `:sandbox <profile>` on a worktree with a live session: apply at the
  next start (the mockup's choice), with `restart` ending and resuming it.
- SBX-62 refuses `X` while a session runs, but there's no stop command yet:
  add one, or let `X` offer to stop it.
- SBX-16 `none`: the harness can't reach its API, so such a profile can't run
  an agent. Warn in the dialog, or offer a host-only policy (local model).
- SBX-1 "add or override": pick one merge rule (the mockup assumed a per-key
  override by profile name).
- SBX-10: say what the 6 hex characters hash (the worktree path, assumed), and
  what shell/logs do for an idle worktree whose container is stopped.
- SBX-32: check secrets per harness, so a profile doesn't warn about keys its
  harness never needs.
