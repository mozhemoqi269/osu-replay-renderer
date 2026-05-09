use std::path::PathBuf;

use crate::osu_mods::parse_mods;

#[derive(Debug)]
pub enum Command {
    Help,
    Render(RenderArgs),
    Autoplay(AutoplayArgs),
    Frame(FrameArgs),
    Frames(FrameSequenceArgs),
    FramesRaw(FrameRawBenchmarkArgs),
    VideoPrototype(VideoPrototypeArgs),
}

#[derive(Debug)]
pub struct RenderArgs {
    pub beatmap: PathBuf,
    pub replay: PathBuf,
    pub output: PathBuf,
    pub skin: Option<PathBuf>,
    pub start_ms: i32,
    pub duration_ms: Option<u32>,
    pub width: u32,
    pub height: u32,
    pub render_scale: RenderScale,
    pub output_scale: OutputScale,
    pub fps: u32,
    pub max_size_mb: u32,
    pub audio_kbps: u32,
    pub hitsound_offset_ms: i32,
}

#[derive(Debug)]
pub struct AutoplayArgs {
    pub beatmap: PathBuf,
    pub output: PathBuf,
    pub skin: Option<PathBuf>,
    pub mods: i32,
    pub start_ms: i32,
    pub duration_ms: Option<u32>,
    pub width: u32,
    pub height: u32,
    pub render_scale: RenderScale,
    pub output_scale: OutputScale,
    pub fps: u32,
    pub max_size_mb: u32,
    pub audio_kbps: u32,
    pub hitsound_offset_ms: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderScale {
    Auto,
    Native,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputScale {
    Full,
    Render,
}

#[derive(Debug)]
pub struct FrameArgs {
    pub beatmap: PathBuf,
    pub replay: PathBuf,
    pub output: PathBuf,
    pub skin: Option<PathBuf>,
    pub time_ms: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug)]
pub struct FrameSequenceArgs {
    pub beatmap: PathBuf,
    pub replay: PathBuf,
    pub output_dir: PathBuf,
    pub skin: Option<PathBuf>,
    pub start_ms: i32,
    pub duration_ms: u32,
    pub fps: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug)]
pub struct FrameRawBenchmarkArgs {
    pub beatmap: PathBuf,
    pub replay: PathBuf,
    pub skin: Option<PathBuf>,
    pub start_ms: i32,
    pub duration_ms: u32,
    pub fps: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug)]
pub struct VideoPrototypeArgs {
    pub beatmap: PathBuf,
    pub replay: PathBuf,
    pub output: PathBuf,
    pub skin: Option<PathBuf>,
    pub start_ms: i32,
    pub duration_ms: u32,
    pub fps: u32,
    pub render_width: u32,
    pub render_height: u32,
    pub output_width: u32,
    pub output_height: u32,
    pub video_kbps: u32,
    pub audio_kbps: u32,
    pub hitsound_offset_ms: i32,
}

pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Command, String> {
    let mut args = args.into_iter();
    match args.next().as_deref() {
        Some("render") => parse_render(args).map(Command::Render),
        Some("autoplay") => parse_autoplay(args).map(Command::Autoplay),
        Some("frame") => parse_frame(args).map(Command::Frame),
        Some("frames") => parse_frames(args).map(Command::Frames),
        Some("frames-raw") => parse_frames_raw(args).map(Command::FramesRaw),
        Some("video-prototype") => parse_video_prototype(args).map(Command::VideoPrototype),
        Some("--help") | Some("-h") | None => Ok(Command::Help),
        Some(command) => Err(format!("unknown command: {command}\n\n{}", help_text())),
    }
}

fn parse_autoplay(args: impl Iterator<Item = String>) -> Result<AutoplayArgs, String> {
    let mut autoplay_args = AutoplayArgs {
        beatmap: PathBuf::new(),
        output: PathBuf::new(),
        skin: None,
        mods: 0,
        start_ms: 0,
        duration_ms: None,
        width: 1920,
        height: 1080,
        render_scale: RenderScale::Native,
        output_scale: OutputScale::Render,
        fps: 60,
        max_size_mb: 50,
        audio_kbps: 128,
        hitsound_offset_ms: 0,
    };

    let mut args = args.peekable();
    while let Some(flag) = args.next() {
        let value = match flag.as_str() {
            "--beatmap"
            | "--output"
            | "--skin"
            | "--mods"
            | "--width"
            | "--height"
            | "--fps"
            | "--max-size-mb"
            | "--audio-kbps"
            | "--start-ms"
            | "--duration-ms"
            | "--render-scale"
            | "--output-scale"
            | "--hitsound-offset-ms" => args
                .next()
                .ok_or_else(|| format!("missing value for {flag}"))?,
            "--help" | "-h" => return Err(help_text()),
            _ => return Err(format!("unknown autoplay option: {flag}")),
        };

        match flag.as_str() {
            "--beatmap" => autoplay_args.beatmap = PathBuf::from(value),
            "--output" => autoplay_args.output = PathBuf::from(value),
            "--skin" => autoplay_args.skin = Some(PathBuf::from(value)),
            "--mods" => autoplay_args.mods |= parse_mods(&value)?,
            "--start-ms" => autoplay_args.start_ms = parse_non_negative_i32(&flag, &value)?,
            "--duration-ms" => autoplay_args.duration_ms = Some(parse_positive_u32(&flag, &value)?),
            "--width" => autoplay_args.width = parse_positive_u32(&flag, &value)?,
            "--height" => autoplay_args.height = parse_positive_u32(&flag, &value)?,
            "--render-scale" => autoplay_args.render_scale = parse_render_scale(&value)?,
            "--output-scale" => autoplay_args.output_scale = parse_output_scale(&value)?,
            "--fps" => autoplay_args.fps = parse_positive_u32(&flag, &value)?,
            "--max-size-mb" => autoplay_args.max_size_mb = parse_positive_u32(&flag, &value)?,
            "--audio-kbps" => autoplay_args.audio_kbps = parse_positive_u32(&flag, &value)?,
            "--hitsound-offset-ms" => autoplay_args.hitsound_offset_ms = parse_i32(&flag, &value)?,
            _ => unreachable!("flag was validated before match"),
        }
    }

    if autoplay_args.beatmap.as_os_str().is_empty() {
        return Err("missing required option: --beatmap".to_string());
    }
    if autoplay_args.output.as_os_str().is_empty() {
        return Err("missing required option: --output".to_string());
    }

    Ok(autoplay_args)
}

fn parse_render(args: impl Iterator<Item = String>) -> Result<RenderArgs, String> {
    let mut render_args = RenderArgs {
        beatmap: PathBuf::new(),
        replay: PathBuf::new(),
        output: PathBuf::new(),
        skin: None,
        start_ms: 0,
        duration_ms: None,
        width: 1920,
        height: 1080,
        render_scale: RenderScale::Native,
        output_scale: OutputScale::Render,
        fps: 60,
        max_size_mb: 50,
        audio_kbps: 128,
        hitsound_offset_ms: 0,
    };

    let mut args = args.peekable();
    while let Some(flag) = args.next() {
        let value = match flag.as_str() {
            "--beatmap"
            | "--replay"
            | "--output"
            | "--skin"
            | "--width"
            | "--height"
            | "--fps"
            | "--max-size-mb"
            | "--audio-kbps"
            | "--start-ms"
            | "--duration-ms"
            | "--render-scale"
            | "--output-scale"
            | "--hitsound-offset-ms" => args
                .next()
                .ok_or_else(|| format!("missing value for {flag}"))?,
            "--help" | "-h" => return Err(help_text()),
            _ => return Err(format!("unknown render option: {flag}")),
        };

        match flag.as_str() {
            "--beatmap" => render_args.beatmap = PathBuf::from(value),
            "--replay" => render_args.replay = PathBuf::from(value),
            "--output" => render_args.output = PathBuf::from(value),
            "--skin" => render_args.skin = Some(PathBuf::from(value)),
            "--start-ms" => render_args.start_ms = parse_non_negative_i32(&flag, &value)?,
            "--duration-ms" => render_args.duration_ms = Some(parse_positive_u32(&flag, &value)?),
            "--width" => render_args.width = parse_positive_u32(&flag, &value)?,
            "--height" => render_args.height = parse_positive_u32(&flag, &value)?,
            "--render-scale" => render_args.render_scale = parse_render_scale(&value)?,
            "--output-scale" => render_args.output_scale = parse_output_scale(&value)?,
            "--fps" => render_args.fps = parse_positive_u32(&flag, &value)?,
            "--max-size-mb" => render_args.max_size_mb = parse_positive_u32(&flag, &value)?,
            "--audio-kbps" => render_args.audio_kbps = parse_positive_u32(&flag, &value)?,
            "--hitsound-offset-ms" => render_args.hitsound_offset_ms = parse_i32(&flag, &value)?,
            _ => unreachable!("flag was validated before match"),
        }
    }

    if render_args.beatmap.as_os_str().is_empty() {
        return Err("missing required option: --beatmap".to_string());
    }
    if render_args.replay.as_os_str().is_empty() {
        return Err("missing required option: --replay".to_string());
    }
    if render_args.output.as_os_str().is_empty() {
        return Err("missing required option: --output".to_string());
    }

    Ok(render_args)
}

fn parse_render_scale(value: &str) -> Result<RenderScale, String> {
    match value {
        "auto" => Ok(RenderScale::Auto),
        "native" => Ok(RenderScale::Native),
        _ => Err("--render-scale must be either auto or native".to_string()),
    }
}

fn parse_output_scale(value: &str) -> Result<OutputScale, String> {
    match value {
        "render" => Ok(OutputScale::Render),
        "full" => Ok(OutputScale::Full),
        _ => Err("--output-scale must be either render or full".to_string()),
    }
}

fn parse_frame(args: impl Iterator<Item = String>) -> Result<FrameArgs, String> {
    let mut frame_args = FrameArgs {
        beatmap: PathBuf::new(),
        replay: PathBuf::new(),
        output: PathBuf::new(),
        skin: None,
        time_ms: 0,
        width: 1920,
        height: 1080,
    };

    let mut args = args.peekable();
    while let Some(flag) = args.next() {
        let value = match flag.as_str() {
            "--beatmap" | "--replay" | "--output" | "--skin" | "--time-ms" | "--width"
            | "--height" => args
                .next()
                .ok_or_else(|| format!("missing value for {flag}"))?,
            "--help" | "-h" => return Err(help_text()),
            _ => return Err(format!("unknown frame option: {flag}")),
        };

        match flag.as_str() {
            "--beatmap" => frame_args.beatmap = PathBuf::from(value),
            "--replay" => frame_args.replay = PathBuf::from(value),
            "--output" => frame_args.output = PathBuf::from(value),
            "--skin" => frame_args.skin = Some(PathBuf::from(value)),
            "--time-ms" => frame_args.time_ms = parse_non_negative_i32(&flag, &value)?,
            "--width" => frame_args.width = parse_positive_u32(&flag, &value)?,
            "--height" => frame_args.height = parse_positive_u32(&flag, &value)?,
            _ => unreachable!("flag was validated before match"),
        }
    }

    if frame_args.beatmap.as_os_str().is_empty() {
        return Err("missing required option: --beatmap".to_string());
    }
    if frame_args.replay.as_os_str().is_empty() {
        return Err("missing required option: --replay".to_string());
    }
    if frame_args.output.as_os_str().is_empty() {
        return Err("missing required option: --output".to_string());
    }

    Ok(frame_args)
}

fn parse_frames(args: impl Iterator<Item = String>) -> Result<FrameSequenceArgs, String> {
    let mut frames_args = FrameSequenceArgs {
        beatmap: PathBuf::new(),
        replay: PathBuf::new(),
        output_dir: PathBuf::new(),
        skin: None,
        start_ms: 0,
        duration_ms: 1000,
        fps: 60,
        width: 1920,
        height: 1080,
    };

    let mut args = args.peekable();
    while let Some(flag) = args.next() {
        let value = match flag.as_str() {
            "--beatmap" | "--replay" | "--output-dir" | "--skin" | "--start-ms"
            | "--duration-ms" | "--fps" | "--width" | "--height" => args
                .next()
                .ok_or_else(|| format!("missing value for {flag}"))?,
            "--help" | "-h" => return Err(help_text()),
            _ => return Err(format!("unknown frames option: {flag}")),
        };

        match flag.as_str() {
            "--beatmap" => frames_args.beatmap = PathBuf::from(value),
            "--replay" => frames_args.replay = PathBuf::from(value),
            "--output-dir" => frames_args.output_dir = PathBuf::from(value),
            "--skin" => frames_args.skin = Some(PathBuf::from(value)),
            "--start-ms" => frames_args.start_ms = parse_non_negative_i32(&flag, &value)?,
            "--duration-ms" => frames_args.duration_ms = parse_positive_u32(&flag, &value)?,
            "--fps" => frames_args.fps = parse_positive_u32(&flag, &value)?,
            "--width" => frames_args.width = parse_positive_u32(&flag, &value)?,
            "--height" => frames_args.height = parse_positive_u32(&flag, &value)?,
            _ => unreachable!("flag was validated before match"),
        }
    }

    if frames_args.beatmap.as_os_str().is_empty() {
        return Err("missing required option: --beatmap".to_string());
    }
    if frames_args.replay.as_os_str().is_empty() {
        return Err("missing required option: --replay".to_string());
    }
    if frames_args.output_dir.as_os_str().is_empty() {
        return Err("missing required option: --output-dir".to_string());
    }

    Ok(frames_args)
}

fn parse_frames_raw(args: impl Iterator<Item = String>) -> Result<FrameRawBenchmarkArgs, String> {
    let mut raw_args = FrameRawBenchmarkArgs {
        beatmap: PathBuf::new(),
        replay: PathBuf::new(),
        skin: None,
        start_ms: 0,
        duration_ms: 1000,
        fps: 60,
        width: 1920,
        height: 1080,
    };

    let mut args = args.peekable();
    while let Some(flag) = args.next() {
        let value = match flag.as_str() {
            "--beatmap" | "--replay" | "--skin" | "--start-ms" | "--duration-ms" | "--fps"
            | "--width" | "--height" => args
                .next()
                .ok_or_else(|| format!("missing value for {flag}"))?,
            "--help" | "-h" => return Err(help_text()),
            _ => return Err(format!("unknown frames-raw option: {flag}")),
        };

        match flag.as_str() {
            "--beatmap" => raw_args.beatmap = PathBuf::from(value),
            "--replay" => raw_args.replay = PathBuf::from(value),
            "--skin" => raw_args.skin = Some(PathBuf::from(value)),
            "--start-ms" => raw_args.start_ms = parse_non_negative_i32(&flag, &value)?,
            "--duration-ms" => raw_args.duration_ms = parse_positive_u32(&flag, &value)?,
            "--fps" => raw_args.fps = parse_positive_u32(&flag, &value)?,
            "--width" => raw_args.width = parse_positive_u32(&flag, &value)?,
            "--height" => raw_args.height = parse_positive_u32(&flag, &value)?,
            _ => unreachable!("flag was validated before match"),
        }
    }

    if raw_args.beatmap.as_os_str().is_empty() {
        return Err("missing required option: --beatmap".to_string());
    }
    if raw_args.replay.as_os_str().is_empty() {
        return Err("missing required option: --replay".to_string());
    }

    Ok(raw_args)
}

fn parse_video_prototype(args: impl Iterator<Item = String>) -> Result<VideoPrototypeArgs, String> {
    let mut video_args = VideoPrototypeArgs {
        beatmap: PathBuf::new(),
        replay: PathBuf::new(),
        output: PathBuf::new(),
        skin: None,
        start_ms: 0,
        duration_ms: 1000,
        fps: 60,
        render_width: 960,
        render_height: 540,
        output_width: 1920,
        output_height: 1080,
        video_kbps: 2500,
        audio_kbps: 128,
        hitsound_offset_ms: 0,
    };

    let mut args = args.peekable();
    while let Some(flag) = args.next() {
        let value = match flag.as_str() {
            "--beatmap"
            | "--replay"
            | "--output"
            | "--skin"
            | "--start-ms"
            | "--duration-ms"
            | "--fps"
            | "--render-width"
            | "--render-height"
            | "--output-width"
            | "--output-height"
            | "--video-kbps"
            | "--audio-kbps"
            | "--hitsound-offset-ms" => args
                .next()
                .ok_or_else(|| format!("missing value for {flag}"))?,
            "--help" | "-h" => return Err(help_text()),
            _ => return Err(format!("unknown video-prototype option: {flag}")),
        };

        match flag.as_str() {
            "--beatmap" => video_args.beatmap = PathBuf::from(value),
            "--replay" => video_args.replay = PathBuf::from(value),
            "--output" => video_args.output = PathBuf::from(value),
            "--skin" => video_args.skin = Some(PathBuf::from(value)),
            "--start-ms" => video_args.start_ms = parse_non_negative_i32(&flag, &value)?,
            "--duration-ms" => video_args.duration_ms = parse_positive_u32(&flag, &value)?,
            "--fps" => video_args.fps = parse_positive_u32(&flag, &value)?,
            "--render-width" => video_args.render_width = parse_positive_u32(&flag, &value)?,
            "--render-height" => video_args.render_height = parse_positive_u32(&flag, &value)?,
            "--output-width" => video_args.output_width = parse_positive_u32(&flag, &value)?,
            "--output-height" => video_args.output_height = parse_positive_u32(&flag, &value)?,
            "--video-kbps" => video_args.video_kbps = parse_positive_u32(&flag, &value)?,
            "--audio-kbps" => video_args.audio_kbps = parse_positive_u32(&flag, &value)?,
            "--hitsound-offset-ms" => video_args.hitsound_offset_ms = parse_i32(&flag, &value)?,
            _ => unreachable!("flag was validated before match"),
        }
    }

    if video_args.beatmap.as_os_str().is_empty() {
        return Err("missing required option: --beatmap".to_string());
    }
    if video_args.replay.as_os_str().is_empty() {
        return Err("missing required option: --replay".to_string());
    }
    if video_args.output.as_os_str().is_empty() {
        return Err("missing required option: --output".to_string());
    }

    Ok(video_args)
}

fn parse_positive_u32(flag: &str, value: &str) -> Result<u32, String> {
    let parsed = value
        .parse::<u32>()
        .map_err(|_| format!("{flag} must be a positive integer"))?;
    if parsed == 0 {
        return Err(format!("{flag} must be greater than 0"));
    }
    Ok(parsed)
}

fn parse_non_negative_i32(flag: &str, value: &str) -> Result<i32, String> {
    let parsed = value
        .parse::<i32>()
        .map_err(|_| format!("{flag} must be a non-negative integer"))?;
    if parsed < 0 {
        return Err(format!("{flag} must be greater than or equal to 0"));
    }
    Ok(parsed)
}

fn parse_i32(flag: &str, value: &str) -> Result<i32, String> {
    value
        .parse::<i32>()
        .map_err(|_| format!("{flag} must be an integer"))
}

pub fn help_text() -> String {
    "usage:\n  osu-render render --beatmap <map.osu|map.osz> --replay <score.osr> --output <out.mp4> [--skin <dir|skin.osk>] [--start-ms 0] [--duration-ms <ms>] [--width 1920] [--height 1080] [--render-scale native|auto] [--output-scale render|full] [--fps 60] [--max-size-mb 50] [--audio-kbps 128] [--hitsound-offset-ms 0]\n  osu-render autoplay --beatmap <map.osu|map.osz> --output <out.mp4> [--mods HD,DT] [--skin <dir|skin.osk>] [--start-ms 0] [--duration-ms <ms>] [--width 1920] [--height 1080] [--render-scale native|auto] [--output-scale render|full] [--fps 60] [--max-size-mb 50] [--audio-kbps 128] [--hitsound-offset-ms 0]\n  osu-render frame --beatmap <map.osu|map.osz> --replay <score.osr> --output <out.png> --time-ms <ms> [--skin <dir|skin.osk>] [--width 1920] [--height 1080]\n  osu-render frames --beatmap <map.osu|map.osz> --replay <score.osr> --output-dir <dir> [--skin <dir|skin.osk>] [--start-ms 0] [--duration-ms 1000] [--fps 60] [--width 1920] [--height 1080]\n  osu-render frames-raw --beatmap <map.osu|map.osz> --replay <score.osr> [--skin <dir|skin.osk>] [--start-ms 0] [--duration-ms 1000] [--fps 60] [--width 1920] [--height 1080]\n  osu-render video-prototype --beatmap <map.osu|map.osz> --replay <score.osr> --output <out.mp4> [--skin <dir|skin.osk>] [--start-ms 0] [--duration-ms 1000] [--fps 60] [--render-width 960] [--render-height 540] [--output-width 1920] [--output-height 1080] [--video-kbps 2500] [--audio-kbps 128] [--hitsound-offset-ms 0]".to_string()
}
