# slipway reporter for Pi

A Pi extension that tells slipway what a Pi session is doing (spec F-13). It
pipes one JSON report per event to `slipway report` and never blocks or breaks
Pi: spawning is fire and forget and every error is swallowed. It only reports
in the interactive TUI (`ctx.mode === "tui"`), so `pi -p` in scripts does not
show up.

| Pi event | report |
|---|---|
| `session_start` | `done` |
| `agent_start` | `working` |
| `ui_prompt_start` ... `ui_prompt_end` | `input`, then `working` |
| `agent_settled` | `done` (`agent_end` is not final: retries follow) |
| `session_shutdown` | `ended` |
| `tool_result` of `edit` / `write` | `edited`: the file's path |
| `tool_result` of `bash` | `commands`: the command |

The session id is the session file's name without `.jsonl` (what `slipway
history` calls the id). The title is the session name, else the first prompt.
The pid is Pi's, the pane is `$TMUX_PANE`.

## Install

Needs `slipway` on `PATH`. Copy or symlink the file into Pi's extension folder:

```sh
mkdir -p ~/.pi/agent/extensions
ln -s "$PWD/slipway-reporter.ts" ~/.pi/agent/extensions/slipway-reporter.ts
```

Or try it once: `pi -e ./slipway-reporter.ts`.

## Status

Written against Pi's extension docs (1.7.0), not run against a real Pi:
the event names and the `tool_result` fields (`toolName`, `input.path`,
`input.command`) follow the documentation.
