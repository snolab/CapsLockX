# CLX Agent Language — Real-Time LLM-to-Input Control System

> **Gone (2026-12-30).** clx has no agent of its own any more. `CLX+M` calls the
> agent of the user, such as Claude Code or Codex, which works with
> [`clx-do`](../dev/clx-do.md). `clx agent`, `clx dino` and `clx observe` were
> removed after 2.2.0-beta.8, with all code that these pages name. The pages
> stay as notes. What follows was true before that.
>
> **Status (2026-12-25).** These pages are design notes, most of them from
> March 2026. Only a small part was built. Each page starts with a line that
> says what exists.
>
> **What exists**, on macOS only:
>
> - `clx agent --prompt "task"` reads the accessibility tree of the front
>   window and takes a screenshot of the screen, asks Gemini, runs the answer
>   line by line and looks again, at most ten rounds. It needs a Gemini key,
>   from Preferences or from `GEMINI_API_KEY`.
> - `clx agent --tree` prints the accessibility tree. `clx agent --exec` runs
>   lines from the standard input. `clx dino` plays the Chrome dinosaur game.
> - The lines it understands: `k`, `m`, `w`, `wf`, `scan`, `scan_stop`, `S`, `?`.
> - Code: `rs/adapters/macos/src/bin/clx-agent.rs`. Prompt:
>   `skills/clx-agent/SKILL.md`.
> - `CLX+M` switches an agent mode on and off, but speech does not reach the
>   agent yet.
>
> **What was never built:** gamepad and MIDI output, several agents at the same
> time (`fork`, `tell`), `react` rules, YOLO, the `winnow` parser, the queue for
> running commands, realtime connections, and an agent for Windows or Linux.
>
> Two other parts look similar and are separate: the chat on `CLX+B`
> (`rs/core/src/agent.rs`), and the lines of `clx do` and plugins
> (`rs/core/src/effects.rs`, see [clx-do](../dev/clx-do.md)).

A token-efficient, streaming DSL designed for LLMs to operate computers in
real-time: keyboard, mouse, gamepad sticks, MIDI, and more.

## Design Documents

| Document | Description |
|---|---|
| [ARCHITECTURE.md](./ARCHITECTURE.md) | System architecture, data flow, latency budget |
| [LANGUAGE.md](./LANGUAGE.md) | Language specification and grammar |
| [SENSE.md](./SENSE.md) | Sensory inputs — everything the LLM can perceive |
| [PROMPTS.md](./PROMPTS.md) | System prompts for each agent mode |
| [MODELS.md](./MODELS.md) | Model overview — when to use which category |
| [MODEL-FAST.md](./MODEL-FAST.md) | Fast streaming models (Groq, Cerebras, local) |
| [MODEL-REASONING.md](./MODEL-REASONING.md) | Reasoning models (Gemini Pro, Claude, o3) |
| [MODEL-REALTIME.md](./MODEL-REALTIME.md) | Realtime bidirectional (Gemini Live, OpenAI RT) |
| [LOCAL-AGENT-MODELS.md](./LOCAL-AGENT-MODELS.md) | Open-source local multimodal agent models — full comparison (intelligence / latency / size / hardware) |
| [TIMESCALE-ARCHITECTURE.md](./TIMESCALE-ARCHITECTURE.md) | Two-layer timescale split: fast reflex (YOLO+rules, <50ms) + slow VLM (rule rewriting + memory) |
| [PARSER.md](./PARSER.md) | Streaming parser design and technology choice |
| [PREPROCESSING.md](./PREPROCESSING.md) | YOLO/STT/OCR preprocessing vs native LLM input |
| [INPUT.md](./INPUT.md) | Input injection APIs (keyboard, mouse, gamepad, MIDI) |
| [GAMES.md](./GAMES.md) | Multi-channel agent swarm architecture for games |
| [GAMES-INPUT-PATTERNS.md](./GAMES-INPUT-PATTERNS.md) | Input patterns for all game genres |
| [DEMO-TARGETS.md](./DEMO-TARGETS.md) | Free real-time games for agent demo showcase |
| [STREAMING-OUTPUT.md](./STREAMING-OUTPUT.md) | Async command queue design for streaming execution |
| [ROADMAP.md](./ROADMAP.md) | Implementation phases and milestones |
| [WINDOWS-BRAINSTORM-LOCAL-FIRST.md](./WINDOWS-BRAINSTORM-LOCAL-FIRST.md) | Windows clx+B (brainstorm) port — local-first Ollama bootstrap design |
