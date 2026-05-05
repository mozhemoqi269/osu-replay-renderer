# Architecture

`osu-replay-renderer` is a standalone renderer, not a bot module.

The bot integration boundary is the CLI:

```text
osu-render render --beatmap <path> --replay <path> --skin <dir> --output <path>
```

The renderer owns:

- osu!standard beatmap parsing
- `.osr` replay parsing
- skin asset loading and fallback
- frame generation
- audio/video muxing
- output size budgeting

The bot owns:

- downloading beatmap/replay files
- choosing skin preset
- queueing render jobs
- enforcing user-facing timeout policy
- sending the output file or link

## First Stable Target

- 1920x1080
- 60fps
- H.264 MP4
- max output size default 50MB
- preinstalled skins only
- no storyboard by default
- osu!standard only

## Render Pipeline

```text
CLI args
  -> validate inputs
  -> parse beatmap
  -> parse replay
  -> resolve skin assets
  -> estimate duration and bitrate budget
  -> generate frames
  -> encode/mux video
  -> write final output
  -> print machine-readable result
```

## Bot Integration Rule

Never import bot source code into this project. If both sides need shared data, use CLI args, JSON output, and stable exit codes.
