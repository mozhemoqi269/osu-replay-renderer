use std::path::PathBuf;

use crate::assets;
use crate::beatmap::{Beatmap, parse_beatmap};
use crate::cli::{OutputScale, RenderArgs, RenderScale};
use crate::osu_mods::{clock_rate_from_mods, output_duration_from_gameplay};
use crate::replay::{ReplayFrame, ReplayMetadata, parse_replay_frames, parse_replay_metadata};
use crate::timeline::{TimelineSummary, summarize_sampled_timeline};
use crate::video::BitrateBudget;

#[derive(Debug)]
pub struct RenderPlan {
    pub beatmap: PathBuf,
    pub beatmap_dir: PathBuf,
    pub replay: PathBuf,
    pub output: PathBuf,
    pub skin: Option<PathBuf>,
    pub replay_metadata: ReplayMetadata,
    pub replay_frames: Vec<ReplayFrame>,
    pub beatmap_metadata: Beatmap,
    pub width: u32,
    pub height: u32,
    pub render_scale: RenderScale,
    pub output_scale: OutputScale,
    pub fps: u32,
    pub start_ms: i32,
    pub duration_ms: Option<u32>,
    pub max_size_mb: u32,
    pub audio_kbps: u32,
    pub hitsound_offset_ms: i32,
    pub clock_rate: f64,
    pub estimated_duration_ms: Option<u32>,
    pub estimated_output_duration_ms: Option<u32>,
    pub video_bitrate_kbps: Option<u32>,
    pub timeline_summary: TimelineSummary,
}

impl RenderPlan {
    pub fn from_args(args: RenderArgs) -> Result<Self, String> {
        let output = args.output.clone();
        let width = args.width;
        let height = args.height;
        let render_scale = args.render_scale;
        let output_scale = args.output_scale;
        let fps = args.fps;
        let start_ms = args.start_ms;
        let duration_ms = args.duration_ms;
        let max_size_mb = args.max_size_mb;
        let audio_kbps = args.audio_kbps;
        let hitsound_offset_ms = args.hitsound_offset_ms;

        let replay_metadata = parse_replay_metadata(&args.replay)?;
        let replay_frames = parse_replay_frames(&replay_metadata)?;
        let clock_rate = clock_rate_from_mods(replay_metadata.mods);
        let resolved_inputs = assets::resolve_inputs(
            &args.beatmap,
            &args.replay,
            args.skin.as_deref(),
            &replay_metadata,
        )?;
        let beatmap_metadata = parse_beatmap(&resolved_inputs.beatmap_path)?;
        let estimated_duration_ms = beatmap_metadata
            .last_object_end_time()
            .map(|time| time.max(0) as u32);
        let estimated_output_duration_ms = estimated_duration_ms
            .map(|duration_ms| output_duration_from_gameplay(duration_ms, clock_rate));
        let bitrate_duration_ms = duration_ms
            .map(|duration_ms| output_duration_from_gameplay(duration_ms, clock_rate))
            .or(estimated_output_duration_ms);
        let video_bitrate_kbps = bitrate_duration_ms
            .map(|duration_ms| BitrateBudget::new(max_size_mb, audio_kbps).video_kbps(duration_ms));
        let render_start_time = start_ms;
        let render_end_time = start_ms + duration_ms.or(estimated_duration_ms).unwrap_or(0) as i32;
        let timeline_summary =
            summarize_sampled_timeline(&replay_frames, render_start_time, render_end_time, fps);

        Ok(Self {
            beatmap: resolved_inputs.beatmap_path,
            beatmap_dir: resolved_inputs.beatmap_dir,
            replay: resolved_inputs.replay_path,
            output,
            skin: resolved_inputs.skin_dir,
            replay_metadata,
            replay_frames,
            beatmap_metadata,
            width,
            height,
            render_scale,
            output_scale,
            fps,
            start_ms,
            duration_ms,
            max_size_mb,
            audio_kbps,
            hitsound_offset_ms,
            clock_rate,
            estimated_duration_ms,
            estimated_output_duration_ms,
            video_bitrate_kbps,
            timeline_summary,
        })
    }

    pub fn to_json(&self) -> String {
        let skin = self
            .skin
            .as_ref()
            .map(|path| format!("\"{}\"", escape_json(&path.display().to_string())))
            .unwrap_or_else(|| "null".to_string());
        let estimated_duration_ms = self
            .estimated_duration_ms
            .map(|value| value.to_string())
            .unwrap_or_else(|| "null".to_string());
        let estimated_output_duration_ms = self
            .estimated_output_duration_ms
            .map(|value| value.to_string())
            .unwrap_or_else(|| "null".to_string());
        let video_bitrate_kbps = self
            .video_bitrate_kbps
            .map(|value| value.to_string())
            .unwrap_or_else(|| "null".to_string());
        let audio_filename = optional_json_string(self.beatmap_metadata.audio_filename.as_deref());
        let background_filename =
            optional_json_string(self.beatmap_metadata.background_filename.as_deref());
        let kind_counts = self.beatmap_metadata.object_kind_counts();
        let replay_frame_count = self.replay_frames.len();
        let replay_start_time = self.replay_frames.first().map(|frame| frame.time);
        let replay_end_time = self.replay_frames.last().map(|frame| frame.time);
        let first_sample = optional_point(self.timeline_summary.first_cursor);
        let last_sample = optional_point(self.timeline_summary.last_cursor);

        format!(
            concat!(
                "{{\n",
                "  \"beatmap\": \"{}\",\n",
                "  \"beatmap_dir\": \"{}\",\n",
                "  \"replay\": \"{}\",\n",
                "  \"output\": \"{}\",\n",
                "  \"skin\": {},\n",
                "  \"beatmap_md5\": \"{}\",\n",
                "  \"player_name\": \"{}\",\n",
                "  \"replay_md5\": \"{}\",\n",
                "  \"game_version\": {},\n",
                "  \"score\": {},\n",
                "  \"max_combo\": {},\n",
                "  \"count_300\": {},\n",
                "  \"count_100\": {},\n",
                "  \"count_50\": {},\n",
                "  \"count_geki\": {},\n",
                "  \"count_katu\": {},\n",
                "  \"count_miss\": {},\n",
                "  \"perfect\": {},\n",
                "  \"mods\": {},\n",
                "  \"life_bar_graph\": \"{}\",\n",
                "  \"timestamp\": {},\n",
                "  \"replay_data_length\": {},\n",
                "  \"replay_frame_count\": {},\n",
                "  \"replay_start_time\": {},\n",
                "  \"replay_end_time\": {},\n",
                "  \"sampled_frame_count\": {},\n",
                "  \"sampled_start_time\": {},\n",
                "  \"sampled_end_time\": {},\n",
                "  \"sampled_first_cursor\": {},\n",
                "  \"sampled_last_cursor\": {},\n",
                "  \"title\": \"{}\",\n",
                "  \"artist\": \"{}\",\n",
                "  \"creator\": \"{}\",\n",
                "  \"version\": \"{}\",\n",
                "  \"beatmap_id\": {},\n",
                "  \"beatmap_set_id\": {},\n",
                "  \"audio_filename\": {},\n",
                "  \"background_filename\": {},\n",
                "  \"hp\": {},\n",
                "  \"cs\": {},\n",
                "  \"od\": {},\n",
                "  \"ar\": {},\n",
                "  \"slider_multiplier\": {},\n",
                "  \"slider_tick_rate\": {},\n",
                "  \"timing_point_count\": {},\n",
                "  \"hit_object_count\": {},\n",
                "  \"circle_count\": {},\n",
                "  \"slider_count\": {},\n",
                "  \"spinner_count\": {},\n",
                "  \"hold_count\": {},\n",
                "  \"width\": {},\n",
                "  \"height\": {},\n",
                "  \"render_scale\": \"{}\",\n",
                "  \"output_scale\": \"{}\",\n",
                "  \"fps\": {},\n",
                "  \"start_ms\": {},\n",
                "  \"duration_ms\": {},\n",
                "  \"max_size_mb\": {},\n",
                "  \"audio_kbps\": {},\n",
                "  \"clock_rate\": {},\n",
                "  \"estimated_duration_ms\": {},\n",
                "  \"estimated_output_duration_ms\": {},\n",
                "  \"video_bitrate_kbps\": {}\n",
                "}}"
            ),
            escape_json(&self.beatmap.display().to_string()),
            escape_json(&self.beatmap_dir.display().to_string()),
            escape_json(&self.replay.display().to_string()),
            escape_json(&self.output.display().to_string()),
            skin,
            escape_json(&self.replay_metadata.beatmap_md5),
            escape_json(&self.replay_metadata.player_name),
            escape_json(&self.replay_metadata.replay_md5),
            self.replay_metadata.game_version,
            self.replay_metadata.score,
            self.replay_metadata.max_combo,
            self.replay_metadata.count_300,
            self.replay_metadata.count_100,
            self.replay_metadata.count_50,
            self.replay_metadata.count_geki,
            self.replay_metadata.count_katu,
            self.replay_metadata.count_miss,
            self.replay_metadata.perfect,
            self.replay_metadata.mods,
            escape_json(&self.replay_metadata.life_bar_graph),
            self.replay_metadata.timestamp,
            self.replay_metadata.replay_data_length,
            replay_frame_count,
            optional_i32(replay_start_time),
            optional_i32(replay_end_time),
            self.timeline_summary.frame_count,
            self.timeline_summary.start_time,
            self.timeline_summary.end_time,
            first_sample,
            last_sample,
            escape_json(&self.beatmap_metadata.title),
            escape_json(&self.beatmap_metadata.artist),
            escape_json(&self.beatmap_metadata.creator),
            escape_json(&self.beatmap_metadata.version),
            optional_i32(self.beatmap_metadata.beatmap_id),
            optional_i32(self.beatmap_metadata.beatmap_set_id),
            audio_filename,
            background_filename,
            self.beatmap_metadata.hp_drain_rate,
            self.beatmap_metadata.circle_size,
            self.beatmap_metadata.overall_difficulty,
            self.beatmap_metadata.approach_rate,
            self.beatmap_metadata.slider_multiplier,
            self.beatmap_metadata.slider_tick_rate,
            self.beatmap_metadata.timing_points.len(),
            self.beatmap_metadata.hit_objects.len(),
            kind_counts.circles,
            kind_counts.sliders,
            kind_counts.spinners,
            kind_counts.holds,
            self.width,
            self.height,
            render_scale_name(self.render_scale),
            output_scale_name(self.output_scale),
            self.fps,
            self.start_ms,
            self.duration_ms
                .map(|value| value.to_string())
                .unwrap_or_else(|| "null".to_string()),
            self.max_size_mb,
            self.audio_kbps,
            self.clock_rate,
            estimated_duration_ms,
            estimated_output_duration_ms,
            video_bitrate_kbps
        )
    }
}

fn optional_point(value: Option<(f64, f64)>) -> String {
    value
        .map(|(x, y)| format!("{{\"x\": {}, \"y\": {}}}", x, y))
        .unwrap_or_else(|| "null".to_string())
}

fn optional_json_string(value: Option<&str>) -> String {
    value
        .map(|value| format!("\"{}\"", escape_json(value)))
        .unwrap_or_else(|| "null".to_string())
}

fn optional_i32(value: Option<i32>) -> String {
    value
        .map(|value| value.to_string())
        .unwrap_or_else(|| "null".to_string())
}

fn render_scale_name(value: RenderScale) -> &'static str {
    match value {
        RenderScale::Auto => "auto",
        RenderScale::Native => "native",
    }
}

fn output_scale_name(value: OutputScale) -> &'static str {
    match value {
        OutputScale::Full => "full",
        OutputScale::Render => "render",
    }
}

fn escape_json(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}
