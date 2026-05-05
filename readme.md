# osu-replay-renderer

Standalone osu!standard replay renderer for fast, bot-friendly MP4 output.

This project is intentionally independent from `osu_bot2.0`. Bot integration should call the `osu-render` CLI as an external binary and read its JSON output.

## Current Status

Alpha. The core render chain works on local fixtures:

- `.osu` and `.osz` beatmap input
- `.osr` replay parsing and cursor interpolation
- `.osk` and extracted skin directory input
- osu!standard hit circles, sliders, cursor, trail, HUD, skin hitsounds, and follow points
- beatmap audio muxing
- H.264/AAC MP4 output through `ffmpeg`
- 1080p60 native render path and faster lower-resolution render output path

This is ready for internal bot integration testing with controlled maps/skins. It is not yet a stable public release.

## Requirements

System commands required at runtime:

```bash
unzip
xz
ffmpeg
```

Rust is required to build from source.

```bash
cargo build --release
```

The binary is:

```text
target/release/osu-render
```

## Usage

Render a replay:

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

Useful options:

- `--render-scale native`: render internally at requested size.
- `--render-scale auto`: choose a smaller internal render size for speed.
- `--output-scale render`: output the internal render size directly.
- `--output-scale full`: scale final video to `--width` and `--height`.
- `--start-ms` and `--duration-ms`: render a clip for validation.

Generate a single PNG frame:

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

Show help:

```bash
osu-render --help
```

## Output Contract

Successful commands print JSON to stdout.

Failed commands print JSON to stderr and exit non-zero:

```json
{
  "ok": false,
  "stage": "render",
  "error": "message"
}
```

This format is intended for bot-side failure reporting, but it should still be treated as alpha until the bot integration is complete.

## Verified Local Command

```bash
cargo run --release -- render \
  --beatmap "fixtures/beatmaps/2435604 r-906 - Panopticon.osz" \
  --replay "fixtures/replays/[Yakumo-Yukari] playing r-906 - Panopticon (Nyanaro) [445's dementia] (2026-05-03_16-33).osr" \
  --skin "fixtures/skins/-       koishi nm (kaoshii + various artist).osk" \
  --output out/follow-points-10s-native-1080p.mp4 \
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

Latest observed result on the development machine:

```text
1920x1080, 60fps, 10.006s
output size: 1,090,536 bytes
video bitrate: about 729kbps
audio bitrate: about 129kbps
renderer elapsed_ms: 18,770
```

## Scope Limits

- osu!standard only
- no storyboard support
- limited skin.ini compatibility
- slider visuals are approximate, though actively improved
- public release packaging and CI are not done
- system `unzip`, `xz`, and `ffmpeg` are still external dependencies
