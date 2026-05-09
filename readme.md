# osu-replay-renderer

Standalone osu!standard replay and autoplay renderer for fast, bot-friendly MP4 output.

This project is intentionally independent from bot code. A bot should call the
`osu-render` CLI as an external binary, pass local beatmap/replay/skin paths, and read
the JSON result printed to stdout or stderr.

## Status

Alpha. The renderer is usable for controlled bot integration and local testing, but it
is not a stable public release yet.

Implemented:

- osu!standard `.osr` replay rendering
- autoplay rendering from only a beatmap, without a replay file
- `.osu` and `.osz` beatmap input
- `.osk`, `.zip`, and extracted skin directory input
- hit circles, sliders, spinner placeholder, cursor, cursor trail, HUD, follow points, and hitbursts
- beatmap background and audio muxing
- skin hitsound mixing
- H.264/AAC MP4 output through `ffmpeg`
- native 1080p60 rendering and lower-resolution rendering
- HUD scaling relative to 1920x1080, so 360p/720p/1080p keep consistent layout proportions

Scope limits:

- osu!standard only
- no storyboard support
- limited `skin.ini` compatibility
- slider visuals and slider ticks are approximate
- Flashlight and Autoplay/Autopilot are visual approximations, not exact osu! client reimplementations
- `.osz` autoplay currently selects the first `.osu` file after sorting archive contents
- system `unzip`, `xz`, and `ffmpeg` are external runtime dependencies

## Requirements

Runtime commands:

```bash
unzip
xz
ffmpeg
```

Build from source:

```bash
cargo build --release
```

Binary path:

```text
target/release/osu-render
```

## Commands

### Render A Replay

Render a replay from a beatmap, replay, and optional skin:

```bash
osu-render render \
  --beatmap map.osz \
  --replay score.osr \
  --skin skin.osk \
  --output out/score.mp4 \
  --width 1920 \
  --height 1080 \
  --fps 60 \
  --render-scale native \
  --output-scale render \
  --max-size-mb 50 \
  --audio-kbps 128
```

Required:

- `--beatmap <map.osu|map.osz>`
- `--replay <score.osr>`
- `--output <out.mp4>`

Useful options:

- `--skin <dir|skin.osk|skin.zip>`: optional skin input.
- `--start-ms <ms>`: render from a gameplay timestamp.
- `--duration-ms <ms>`: render only a clip.
- `--width <px>` and `--height <px>`: requested output size. Defaults to `1920x1080`.
- `--fps <n>`: defaults to `60`.
- `--render-scale native`: render internally at requested size.
- `--render-scale auto`: choose a smaller internal render size for speed.
- `--output-scale render`: output the internal render size directly.
- `--output-scale full`: scale final video to `--width` and `--height`.
- `--max-size-mb <n>`: bitrate budget target.
- `--audio-kbps <n>`: AAC audio bitrate.
- `--hitsound-offset-ms <ms>`: shift mixed hitsounds.

### Render Autoplay

Render an in-game style autoplay video without a replay file:

```bash
osu-render autoplay \
  --beatmap map.osz \
  --skin skin.osk \
  --output out/autoplay.mp4 \
  --mods HD,DT \
  --width 1920 \
  --height 1080 \
  --fps 60
```

Required:

- `--beatmap <map.osu|map.osz>`
- `--output <out.mp4>`

Autoplay behavior:

- The displayed player name is always `auto-play`.
- The command always adds the `AT` mod internally.
- User-specified `--mods` are applied on top of `AT`.
- DT/NC/HT change render duration and audio speed.
- EZ/HR change difficulty values and object size/position.
- HD/FL/SO/AP affect visuals as supported by the renderer.

Examples:

```bash
osu-render autoplay --beatmap map.osu --output out/auto.mp4
osu-render autoplay --beatmap map.osu --output out/auto-hddt.mp4 --mods HDDT
osu-render autoplay --beatmap map.osz --output out/auto-fl.mp4 --mods FL --duration-ms 30000
```

### Generate A Single Frame

Render one PNG frame from a replay:

```bash
osu-render frame \
  --beatmap map.osz \
  --replay score.osr \
  --skin skin.osk \
  --output out/frame.png \
  --time-ms 60000 \
  --width 1920 \
  --height 1080
```

### Frame Sequence And Benchmarking

Write a PNG sequence:

```bash
osu-render frames \
  --beatmap map.osz \
  --replay score.osr \
  --skin skin.osk \
  --output-dir out/frames \
  --start-ms 0 \
  --duration-ms 1000 \
  --fps 60
```

Benchmark raw frame rendering without writing images:

```bash
osu-render frames-raw \
  --beatmap map.osz \
  --replay score.osr \
  --skin skin.osk \
  --start-ms 0 \
  --duration-ms 1000 \
  --fps 60
```

## Mod Support

The renderer reads mod bits from `.osr` files for replay rendering. For autoplay, pass
mods with `--mods`.

`--mods` accepts:

- comma-separated acronyms: `HD,DT`
- concatenated acronyms: `HDDT`
- plus-separated acronyms: `HD+DT`
- integer bitmask: `72`

Supported with gameplay/rendering effects:

- `DT`, `NC`: 1.5x clock rate.
- `HT`: 0.75x clock rate.
- `EZ`: lower HP/CS/OD/AR.
- `HR`: higher HP/CS/OD/AR and vertical playfield mirror.
- `HD`: hidden object fade behavior.
- `FL`: flashlight overlay.
- `SO`: spinner auto-spin cursor behavior.
- `AT`, `AP`: generated automatic cursor path.

Recognized and displayed as mod badges:

```text
NF EZ TD HD HR SD DT RX HT NC FL AT SO AP PF V2
```

Display rules:

- `NC` implies `DT`, so only `NC` is displayed.
- `PF` implies `SD`, so only `PF` is displayed.

Notes:

- `NC` currently uses DT speed behavior. Nightcore-specific audio effects are not implemented.
- `RX`, `NF`, `SD`, `PF`, and `V2` mostly affect rules/scoring in osu!, so they are currently recognized and displayed but do not substantially change the rendered picture.
- Mode-specific mods from other rulesets, such as mania key mods, are intentionally not accepted by the `autoplay --mods` parser and are not displayed by the std renderer.

## Bot Integration

Treat `osu-render` as a subprocess.

Recommended replay render command:

```bash
target/release/osu-render render \
  --beatmap "$BEATMAP_PATH" \
  --replay "$REPLAY_PATH" \
  --skin "$SKIN_PATH" \
  --output "$OUTPUT_MP4" \
  --width 1920 \
  --height 1080 \
  --fps 60 \
  --render-scale native \
  --output-scale render \
  --max-size-mb 50 \
  --audio-kbps 128
```

Recommended autoplay command:

```bash
target/release/osu-render autoplay \
  --beatmap "$BEATMAP_PATH" \
  --skin "$SKIN_PATH" \
  --output "$OUTPUT_MP4" \
  --mods "$MODS" \
  --width 1920 \
  --height 1080 \
  --fps 60 \
  --render-scale native \
  --output-scale render \
  --max-size-mb 50 \
  --audio-kbps 128
```

For clips, add:

```bash
--start-ms 60000 --duration-ms 30000
```

Successful commands print JSON to stdout. Example autoplay result:

```json
{
  "output": "out/autoplay.mp4",
  "beatmap": ".cache/extracted/beatmaps/example/map.osu",
  "beatmap_dir": ".cache/extracted/beatmaps/example",
  "audio": ".cache/extracted/beatmaps/example/audio.ogg",
  "player_name": "auto-play",
  "mods": 2120,
  "render_width": 1920,
  "render_height": 1080,
  "output_width": 1920,
  "output_height": 1080,
  "fps": 60,
  "frame_count": 1200,
  "duration_ms": 20000,
  "clock_rate": 1.5,
  "video_kbps": 2500,
  "elapsed_ms": 12345,
  "output_bytes": 1234567
}
```

Failed commands print JSON to stderr and exit non-zero:

```json
{
  "ok": false,
  "stage": "render",
  "error": "message"
}
```

Bot-side guidance:

- Use absolute paths when possible.
- Capture stdout for success JSON and stderr for failure JSON.
- Check process exit code first; non-zero means the output file should be treated as failed.
- Do not parse human text from stderr; use the JSON `stage` and `error` fields.
- Keep one render job per process. The renderer is designed as a CLI worker, not a long-running daemon.
- Defaults are `1920x1080` and `60fps`; pass explicit values from bot config to avoid surprises.

## Resolution

Default output is `1920x1080` at `60fps`.

The CLI currently accepts explicit dimensions:

```bash
--width 1280 --height 720
--width 1920 --height 1080
```

HUD and overlay elements are scaled from a 1920x1080 baseline, so lower resolutions
should keep the same relative layout instead of using oversized fixed-pixel HUD assets.

## Verified Local Commands

Replay smoke test:

```bash
cargo run --release -- render \
  --beatmap "fixtures/beatmaps/2435604 r-906 - Panopticon.osz" \
  --replay "fixtures/replays/[Yakumo-Yukari] playing r-906 - Panopticon (Nyanaro) [445's dementia] (2026-05-03_16-33).osr" \
  --skin "fixtures/skins/-       koishi nm (kaoshii + various artist).osk" \
  --output out/replay-smoke.mp4 \
  --start-ms 0 \
  --duration-ms 10000 \
  --width 1920 \
  --height 1080 \
  --fps 60 \
  --render-scale native \
  --output-scale render \
  --max-size-mb 50 \
  --audio-kbps 128
```

Autoplay smoke test:

```bash
cargo run --release -- autoplay \
  --beatmap "fixtures/beatmaps/2435604 r-906 - Panopticon.osz" \
  --skin "fixtures/skins/-       koishi nm (kaoshii + various artist).osk" \
  --output out/autoplay-hddt-smoke.mp4 \
  --mods HD,DT \
  --start-ms 10000 \
  --duration-ms 1000 \
  --width 640 \
  --height 360 \
  --fps 30 \
  --max-size-mb 10
```

Latest observed autoplay smoke result:

```text
output: out/autoplay-hddt-smoke.mp4
player_name: auto-play
mods: 2120
clock_rate: 1.5
render: 640x360 @ 30fps
duration_ms: 667
frame_count: 21
```
