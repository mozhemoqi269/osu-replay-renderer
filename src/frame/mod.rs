use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use image::{ColorType, DynamicImage, GenericImageView, ImageFormat, ImageReader, RgbaImage};

use crate::assets;
use crate::beatmap::{Beatmap, ComboColor, HitObject, HitObjectKind, parse_beatmap};
use crate::cli::{
    AutoplayArgs, FrameArgs, FrameRawBenchmarkArgs, FrameSequenceArgs, VideoPrototypeArgs,
};
use crate::osu_mods::{
    MOD_AUTOPILOT, MOD_AUTOPLAY, MOD_DOUBLE_TIME, MOD_EASY, MOD_FLASHLIGHT, MOD_HALF_TIME,
    MOD_HARD_ROCK, MOD_HIDDEN, MOD_NIGHTCORE, MOD_NO_FAIL, MOD_PERFECT, MOD_RELAX, MOD_SCORE_V2,
    MOD_SPUN_OUT, MOD_SUDDEN_DEATH, MOD_TOUCH_DEVICE, clock_rate_from_mods, display_mods,
    gameplay_time_at, has_easy, has_flashlight, has_hard_rock, has_hidden, has_spun_out,
};
use crate::replay::{ReplayFrame, ReplayMetadata, parse_replay_frames, parse_replay_metadata};
use crate::timeline::{SampledCursor, sample_cursor_at};

const OSU_PLAYFIELD_WIDTH: f64 = 512.0;
const OSU_PLAYFIELD_HEIGHT: f64 = 384.0;
const HIT_OBJECT_FADE_OUT_MS: i32 = 140;
const SLIDER_FADE_OUT_MS: i32 = 220;
const SPINNER_FADE_OUT_MS: i32 = 450;
const SLIDER_HEAD_ACTIVE_FADE_MS: i32 = 130;
const SLIDER_COMBO_FADE_MS: i32 = 90;
const CURSOR_TRAIL_MS: i32 = 260;
const DRAW_CURSOR_TRAIL: bool = true;

#[derive(Debug)]
pub struct FrameResult {
    pub output: PathBuf,
    pub beatmap: PathBuf,
    pub beatmap_dir: PathBuf,
    pub skin: Option<PathBuf>,
    pub time_ms: i32,
    pub width: u32,
    pub height: u32,
    pub cursor: Option<SampledCursor>,
    pub background: Option<PathBuf>,
    pub background_loaded: bool,
    pub skin_asset_count: usize,
    pub cursor_trail_count: usize,
    pub visible_slider_body_count: usize,
    pub visible_object_count: usize,
}

#[derive(Debug)]
pub struct FrameSequenceResult {
    pub output_dir: PathBuf,
    pub beatmap: PathBuf,
    pub beatmap_dir: PathBuf,
    pub skin: Option<PathBuf>,
    pub start_ms: i32,
    pub duration_ms: u32,
    pub clock_rate: f64,
    pub fps: u32,
    pub width: u32,
    pub height: u32,
    pub frame_count: u32,
    pub elapsed_ms: u128,
    pub avg_frame_ms: f64,
    pub background_loaded: bool,
    pub skin_asset_count: usize,
    pub total_visible_object_count: usize,
    pub total_visible_slider_body_count: usize,
    pub total_active_object_count: usize,
    pub avg_active_objects: f64,
}

#[derive(Debug)]
pub struct FrameRawBenchmarkResult {
    pub beatmap: PathBuf,
    pub beatmap_dir: PathBuf,
    pub skin: Option<PathBuf>,
    pub start_ms: i32,
    pub duration_ms: u32,
    pub clock_rate: f64,
    pub fps: u32,
    pub width: u32,
    pub height: u32,
    pub frame_count: u32,
    pub elapsed_ms: u128,
    pub avg_frame_ms: f64,
    pub buffer_bytes: usize,
    pub checksum: u64,
    pub background_loaded: bool,
    pub skin_asset_count: usize,
    pub total_visible_object_count: usize,
    pub total_visible_slider_body_count: usize,
    pub total_active_object_count: usize,
    pub avg_active_objects: f64,
}

pub(crate) struct RawFrameRenderPlan {
    context: FrameRenderContext,
    base_canvas: Canvas,
    frame_canvas: Canvas,
    background_loaded: bool,
    prepared_skin_assets: PreparedSkinAssets,
    prepared_hit_objects: PreparedHitObjects,
    active_objects: ActiveObjectTimeline,
    pub start_ms: i32,
    pub duration_ms: u32,
    pub clock_rate: f64,
    pub fps: u32,
    pub width: u32,
    pub height: u32,
    pub frame_count: u32,
}

pub fn render_frame_from_args(args: FrameArgs) -> Result<FrameResult, String> {
    let context =
        FrameRenderContext::from_inputs(&args.beatmap, &args.replay, args.skin.as_deref())?;
    let cursor = sample_cursor_for_mods(
        &context.beatmap,
        &context.replay_frames,
        args.time_ms,
        context.replay_visual_timeline.mods(),
    );
    let transform = PlayfieldTransform::new(args.width, args.height);
    let prepared_skin_assets = PreparedSkinAssets::new(
        &context.skin_assets,
        transform,
        context.beatmap.circle_size,
        args.width,
        args.height,
    );
    let prepared_hit_objects =
        PreparedHitObjects::new(&context.beatmap, transform, args.width, args.height, false);
    let preview = render_preview_png(
        &args.output,
        &context.beatmap,
        &context.replay_visual_timeline,
        context.background_image.as_ref(),
        &prepared_skin_assets,
        &prepared_hit_objects,
        &context.replay_frames,
        cursor,
        None,
        args.time_ms,
        args.width,
        args.height,
    )?;

    Ok(FrameResult {
        output: args.output,
        beatmap: context.beatmap_path,
        beatmap_dir: context.beatmap_dir,
        skin: context.skin_dir,
        time_ms: args.time_ms,
        width: args.width,
        height: args.height,
        cursor,
        background: context.background_path,
        background_loaded: preview.background_loaded,
        skin_asset_count: context.skin_assets.loaded_count(),
        cursor_trail_count: cursor
            .map(|_| {
                cursor_trail_count(
                    &context.beatmap,
                    &context.replay_frames,
                    context.replay_visual_timeline.mods(),
                    args.time_ms,
                )
            })
            .unwrap_or(0),
        visible_slider_body_count: preview.visible_slider_body_count,
        visible_object_count: preview.visible_object_count,
    })
}

pub fn render_frame_sequence_from_args(
    args: FrameSequenceArgs,
) -> Result<FrameSequenceResult, String> {
    let context =
        FrameRenderContext::from_inputs(&args.beatmap, &args.replay, args.skin.as_deref())?;
    fs::create_dir_all(&args.output_dir)
        .map_err(|error| format!("create output dir {}: {error}", args.output_dir.display()))?;

    let frame_count = target_sequence_frame_count(args.duration_ms, args.fps);
    let transform = PlayfieldTransform::new(args.width, args.height);
    let prepared_skin_assets = PreparedSkinAssets::new(
        &context.skin_assets,
        transform,
        context.beatmap.circle_size,
        args.width,
        args.height,
    );
    let prepared_hit_objects =
        PreparedHitObjects::new(&context.beatmap, transform, args.width, args.height, true);
    let (base_canvas, base_background_loaded) =
        build_base_canvas(args.width, args.height, context.background_image.as_ref())?;
    let start = Instant::now();
    let mut total_visible_object_count = 0_usize;
    let mut total_visible_slider_body_count = 0_usize;
    let mut background_loaded = false;
    let mut total_active_object_count = 0_usize;
    let mut active_objects = ActiveObjectTimeline::new(
        &context.beatmap.hit_objects,
        approach_preempt_ms(context.beatmap.approach_rate),
    );
    let clock_rate = clock_rate_from_mods(context.replay_visual_timeline.mods());

    for frame_index in 0..frame_count {
        let time_ms = gameplay_time_at(
            args.start_ms,
            frame_time_ms(frame_index, args.fps),
            clock_rate,
        );
        let cursor = sample_cursor_for_mods(
            &context.beatmap,
            &context.replay_frames,
            time_ms,
            context.replay_visual_timeline.mods(),
        );
        let active_indices = active_objects.update(&context.beatmap.hit_objects, time_ms);
        total_active_object_count += active_indices.len();
        let output = args.output_dir.join(format!("frame-{frame_index:06}.png"));
        let preview = render_preview_png_from_base(
            &output,
            &base_canvas,
            base_background_loaded,
            &context.beatmap,
            &context.replay_visual_timeline,
            active_indices,
            &prepared_skin_assets,
            &prepared_hit_objects,
            &context.replay_frames,
            cursor,
            None,
            time_ms,
            args.width,
            args.height,
        )?;
        total_visible_object_count += preview.visible_object_count;
        total_visible_slider_body_count += preview.visible_slider_body_count;
        background_loaded |= preview.background_loaded;
    }

    let elapsed_ms = start.elapsed().as_millis();
    let avg_frame_ms = if frame_count == 0 {
        0.0
    } else {
        elapsed_ms as f64 / frame_count as f64
    };

    Ok(FrameSequenceResult {
        output_dir: args.output_dir,
        beatmap: context.beatmap_path,
        beatmap_dir: context.beatmap_dir,
        skin: context.skin_dir,
        start_ms: args.start_ms,
        duration_ms: args.duration_ms,
        clock_rate,
        fps: args.fps,
        width: args.width,
        height: args.height,
        frame_count,
        elapsed_ms,
        avg_frame_ms,
        background_loaded,
        skin_asset_count: context.skin_assets.loaded_count(),
        total_visible_object_count,
        total_visible_slider_body_count,
        total_active_object_count,
        avg_active_objects: average_count(total_active_object_count, frame_count),
    })
}

pub fn benchmark_raw_frames_from_args(
    args: FrameRawBenchmarkArgs,
) -> Result<FrameRawBenchmarkResult, String> {
    let context =
        FrameRenderContext::from_inputs(&args.beatmap, &args.replay, args.skin.as_deref())?;
    let frame_count = target_sequence_frame_count(args.duration_ms, args.fps);
    let transform = PlayfieldTransform::new(args.width, args.height);
    let prepared_skin_assets = PreparedSkinAssets::new(
        &context.skin_assets,
        transform,
        context.beatmap.circle_size,
        args.width,
        args.height,
    );
    let prepared_hit_objects =
        PreparedHitObjects::new(&context.beatmap, transform, args.width, args.height, true);
    let (base_canvas, background_loaded) =
        build_base_canvas(args.width, args.height, context.background_image.as_ref())?;
    let buffer_bytes = base_canvas.pixels.len();
    let start = Instant::now();
    let mut checksum = 0_u64;
    let mut total_visible_object_count = 0_usize;
    let mut total_visible_slider_body_count = 0_usize;
    let mut total_active_object_count = 0_usize;
    let mut active_objects = ActiveObjectTimeline::new(
        &context.beatmap.hit_objects,
        approach_preempt_ms(context.beatmap.approach_rate),
    );
    let clock_rate = clock_rate_from_mods(context.replay_visual_timeline.mods());
    let mut frame_canvas = base_canvas.clone();

    for frame_index in 0..frame_count {
        let time_ms = gameplay_time_at(
            args.start_ms,
            frame_time_ms(frame_index, args.fps),
            clock_rate,
        );
        let cursor = sample_cursor_for_mods(
            &context.beatmap,
            &context.replay_frames,
            time_ms,
            context.replay_visual_timeline.mods(),
        );
        let active_indices = active_objects.update(&context.beatmap.hit_objects, time_ms);
        total_active_object_count += active_indices.len();
        let preview = render_preview_canvas_into(
            &mut frame_canvas,
            &base_canvas,
            background_loaded,
            &context.beatmap,
            &context.replay_visual_timeline,
            active_indices,
            &prepared_skin_assets,
            &prepared_hit_objects,
            &context.replay_frames,
            cursor,
            None,
            time_ms,
            args.width,
            args.height,
        );
        checksum = checksum.wrapping_add(sampled_canvas_checksum(&frame_canvas, frame_index));
        total_visible_object_count += preview.visible_object_count;
        total_visible_slider_body_count += preview.visible_slider_body_count;
    }

    let elapsed_ms = start.elapsed().as_millis();
    let avg_frame_ms = if frame_count == 0 {
        0.0
    } else {
        elapsed_ms as f64 / frame_count as f64
    };

    Ok(FrameRawBenchmarkResult {
        beatmap: context.beatmap_path,
        beatmap_dir: context.beatmap_dir,
        skin: context.skin_dir,
        start_ms: args.start_ms,
        duration_ms: args.duration_ms,
        clock_rate,
        fps: args.fps,
        width: args.width,
        height: args.height,
        frame_count,
        elapsed_ms,
        avg_frame_ms,
        buffer_bytes,
        checksum,
        background_loaded,
        skin_asset_count: context.skin_assets.loaded_count(),
        total_visible_object_count,
        total_visible_slider_body_count,
        total_active_object_count,
        avg_active_objects: average_count(total_active_object_count, frame_count),
    })
}

pub(crate) fn raw_frame_plan_from_video_args(
    args: &VideoPrototypeArgs,
) -> Result<RawFrameRenderPlan, String> {
    let context =
        FrameRenderContext::from_inputs(&args.beatmap, &args.replay, args.skin.as_deref())?;
    RawFrameRenderPlan::new(
        context,
        args.start_ms,
        args.duration_ms,
        args.fps,
        args.render_width,
        args.render_height,
    )
}

pub(crate) fn raw_frame_plan_from_autoplay_args(
    args: &AutoplayArgs,
    duration_ms: u32,
    render_width: u32,
    render_height: u32,
) -> Result<RawFrameRenderPlan, String> {
    let context = FrameRenderContext::from_autoplay_inputs(
        &args.beatmap,
        args.skin.as_deref(),
        args.mods | MOD_AUTOPLAY,
    )?;
    RawFrameRenderPlan::new(
        context,
        args.start_ms,
        duration_ms,
        args.fps,
        render_width,
        render_height,
    )
}

impl FrameResult {
    pub fn to_json(&self) -> String {
        let skin = self
            .skin
            .as_ref()
            .map(|path| format!("\"{}\"", escape_json(&path.display().to_string())))
            .unwrap_or_else(|| "null".to_string());
        let cursor = self
            .cursor
            .map(|cursor| {
                format!(
                    "{{\"x\": {}, \"y\": {}, \"keys\": {}}}",
                    cursor.x, cursor.y, cursor.keys
                )
            })
            .unwrap_or_else(|| "null".to_string());

        format!(
            concat!(
                "{{\n",
                "  \"output\": \"{}\",\n",
                "  \"beatmap\": \"{}\",\n",
                "  \"beatmap_dir\": \"{}\",\n",
                "  \"skin\": {},\n",
                "  \"time_ms\": {},\n",
                "  \"width\": {},\n",
                "  \"height\": {},\n",
                "  \"cursor\": {},\n",
                "  \"background\": {},\n",
                "  \"background_loaded\": {},\n",
                "  \"skin_asset_count\": {},\n",
                "  \"cursor_trail_count\": {},\n",
                "  \"visible_slider_body_count\": {},\n",
                "  \"visible_object_count\": {}\n",
                "}}"
            ),
            escape_json(&self.output.display().to_string()),
            escape_json(&self.beatmap.display().to_string()),
            escape_json(&self.beatmap_dir.display().to_string()),
            skin,
            self.time_ms,
            self.width,
            self.height,
            cursor,
            optional_path_json(self.background.as_deref()),
            self.background_loaded,
            self.skin_asset_count,
            self.cursor_trail_count,
            self.visible_slider_body_count,
            self.visible_object_count
        )
    }
}

impl FrameSequenceResult {
    pub fn to_json(&self) -> String {
        let skin = self
            .skin
            .as_ref()
            .map(|path| format!("\"{}\"", escape_json(&path.display().to_string())))
            .unwrap_or_else(|| "null".to_string());

        format!(
            concat!(
                "{{\n",
                "  \"output_dir\": \"{}\",\n",
                "  \"beatmap\": \"{}\",\n",
                "  \"beatmap_dir\": \"{}\",\n",
                "  \"skin\": {},\n",
                "  \"start_ms\": {},\n",
                "  \"duration_ms\": {},\n",
                "  \"clock_rate\": {},\n",
                "  \"fps\": {},\n",
                "  \"width\": {},\n",
                "  \"height\": {},\n",
                "  \"frame_count\": {},\n",
                "  \"elapsed_ms\": {},\n",
                "  \"avg_frame_ms\": {},\n",
                "  \"background_loaded\": {},\n",
                "  \"skin_asset_count\": {},\n",
                "  \"total_visible_slider_body_count\": {},\n",
                "  \"total_active_object_count\": {},\n",
                "  \"avg_active_objects\": {},\n",
                "  \"total_visible_object_count\": {}\n",
                "}}"
            ),
            escape_json(&self.output_dir.display().to_string()),
            escape_json(&self.beatmap.display().to_string()),
            escape_json(&self.beatmap_dir.display().to_string()),
            skin,
            self.start_ms,
            self.duration_ms,
            self.clock_rate,
            self.fps,
            self.width,
            self.height,
            self.frame_count,
            self.elapsed_ms,
            self.avg_frame_ms,
            self.background_loaded,
            self.skin_asset_count,
            self.total_visible_slider_body_count,
            self.total_active_object_count,
            self.avg_active_objects,
            self.total_visible_object_count
        )
    }
}

impl FrameRawBenchmarkResult {
    pub fn to_json(&self) -> String {
        let skin = self
            .skin
            .as_ref()
            .map(|path| format!("\"{}\"", escape_json(&path.display().to_string())))
            .unwrap_or_else(|| "null".to_string());

        format!(
            concat!(
                "{{\n",
                "  \"beatmap\": \"{}\",\n",
                "  \"beatmap_dir\": \"{}\",\n",
                "  \"skin\": {},\n",
                "  \"start_ms\": {},\n",
                "  \"duration_ms\": {},\n",
                "  \"clock_rate\": {},\n",
                "  \"fps\": {},\n",
                "  \"width\": {},\n",
                "  \"height\": {},\n",
                "  \"frame_count\": {},\n",
                "  \"elapsed_ms\": {},\n",
                "  \"avg_frame_ms\": {},\n",
                "  \"buffer_bytes\": {},\n",
                "  \"checksum\": {},\n",
                "  \"background_loaded\": {},\n",
                "  \"skin_asset_count\": {},\n",
                "  \"total_visible_slider_body_count\": {},\n",
                "  \"total_active_object_count\": {},\n",
                "  \"avg_active_objects\": {},\n",
                "  \"total_visible_object_count\": {}\n",
                "}}"
            ),
            escape_json(&self.beatmap.display().to_string()),
            escape_json(&self.beatmap_dir.display().to_string()),
            skin,
            self.start_ms,
            self.duration_ms,
            self.clock_rate,
            self.fps,
            self.width,
            self.height,
            self.frame_count,
            self.elapsed_ms,
            self.avg_frame_ms,
            self.buffer_bytes,
            self.checksum,
            self.background_loaded,
            self.skin_asset_count,
            self.total_visible_slider_body_count,
            self.total_active_object_count,
            self.avg_active_objects,
            self.total_visible_object_count
        )
    }
}

struct FrameRenderContext {
    beatmap_path: PathBuf,
    beatmap_dir: PathBuf,
    skin_dir: Option<PathBuf>,
    beatmap: Beatmap,
    replay_visual_timeline: ReplayVisualTimeline,
    replay_frames: Vec<ReplayFrame>,
    background_path: Option<PathBuf>,
    background_image: Option<DynamicImage>,
    skin_assets: SkinAssets,
}

impl RawFrameRenderPlan {
    fn new(
        context: FrameRenderContext,
        start_ms: i32,
        duration_ms: u32,
        fps: u32,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        let frame_count = target_sequence_frame_count(duration_ms, fps);
        let clock_rate = clock_rate_from_mods(context.replay_visual_timeline.mods());
        let transform = PlayfieldTransform::new(width, height);
        let prepared_skin_assets = PreparedSkinAssets::new(
            &context.skin_assets,
            transform,
            context.beatmap.circle_size,
            width,
            height,
        );
        let prepared_hit_objects =
            PreparedHitObjects::new(&context.beatmap, transform, width, height, true);
        let (base_canvas, background_loaded) =
            build_base_canvas(width, height, context.background_image.as_ref())?;
        let frame_canvas = base_canvas.clone();
        let active_objects = ActiveObjectTimeline::new(
            &context.beatmap.hit_objects,
            approach_preempt_ms(context.beatmap.approach_rate),
        );

        Ok(Self {
            context,
            base_canvas,
            frame_canvas,
            background_loaded,
            prepared_skin_assets,
            prepared_hit_objects,
            active_objects,
            start_ms,
            duration_ms,
            clock_rate,
            fps,
            width,
            height,
            frame_count,
        })
    }

    pub(crate) fn render_frame_pixels_into_buffer(
        &mut self,
        frame_index: u32,
        mut buffer: Vec<u8>,
    ) -> Vec<u8> {
        if buffer.len() != self.base_canvas.pixels.len() {
            buffer.resize(self.base_canvas.pixels.len(), 0);
        }
        let original_canvas = std::mem::replace(
            &mut self.frame_canvas,
            Canvas::from_pixels(self.width, self.height, buffer),
        );
        self.render_frame_canvas(frame_index);
        let rendered_canvas = std::mem::replace(&mut self.frame_canvas, original_canvas);
        rendered_canvas.pixels
    }

    fn render_frame_canvas(&mut self, frame_index: u32) {
        let time_ms = gameplay_time_at(
            self.start_ms,
            frame_time_ms(frame_index, self.fps),
            self.clock_rate,
        );
        let cursor = sample_cursor_for_mods(
            &self.context.beatmap,
            &self.context.replay_frames,
            time_ms,
            self.context.replay_visual_timeline.mods(),
        );
        let active_indices = self
            .active_objects
            .update(&self.context.beatmap.hit_objects, time_ms);
        render_preview_canvas_into(
            &mut self.frame_canvas,
            &self.base_canvas,
            self.background_loaded,
            &self.context.beatmap,
            &self.context.replay_visual_timeline,
            active_indices,
            &self.prepared_skin_assets,
            &self.prepared_hit_objects,
            &self.context.replay_frames,
            cursor,
            None,
            time_ms,
            self.width,
            self.height,
        );
    }

    pub(crate) fn beatmap(&self) -> &Beatmap {
        &self.context.beatmap
    }

    pub(crate) fn replay_frames(&self) -> &[ReplayFrame] {
        &self.context.replay_frames
    }

    pub(crate) fn clock_rate(&self) -> f64 {
        self.clock_rate
    }

    pub(crate) fn skin_dir(&self) -> Option<&Path> {
        self.context.skin_dir.as_deref()
    }

    pub(crate) fn is_miss_at_object(&self, object_index: usize) -> bool {
        self.context
            .replay_visual_timeline
            .judgement_for_object(object_index)
            == Some(JudgementResult::Miss)
    }

    pub(crate) fn judgement_for_object(&self, object_index: usize) -> Option<JudgementResult> {
        self.context
            .replay_visual_timeline
            .judgement_for_object(object_index)
    }
}

impl FrameRenderContext {
    fn from_inputs(beatmap: &Path, replay: &Path, skin: Option<&Path>) -> Result<Self, String> {
        let replay_metadata = parse_replay_metadata(replay)?;
        Self::from_metadata(beatmap, replay, skin, &replay_metadata)
    }

    fn from_metadata(
        beatmap: &Path,
        replay: &Path,
        skin: Option<&Path>,
        replay_metadata: &ReplayMetadata,
    ) -> Result<Self, String> {
        let replay_frames = parse_replay_frames(replay_metadata)?;
        let resolved_inputs = assets::resolve_inputs(beatmap, replay, skin, replay_metadata)?;
        let beatmap = apply_gameplay_mods(
            parse_beatmap(&resolved_inputs.beatmap_path)?,
            replay_metadata.mods,
        );
        let replay_visual_timeline =
            ReplayVisualTimeline::new(&beatmap, replay_metadata, &replay_frames);
        let background_path = resolve_background_path(&resolved_inputs.beatmap_dir, &beatmap);
        let background_image = background_path
            .as_deref()
            .and_then(|path| load_background(path).ok());
        let skin_assets = resolved_inputs
            .skin_dir
            .as_deref()
            .map(load_skin_assets)
            .unwrap_or_default();

        Ok(Self {
            beatmap_path: resolved_inputs.beatmap_path,
            beatmap_dir: resolved_inputs.beatmap_dir,
            skin_dir: resolved_inputs.skin_dir,
            beatmap,
            replay_visual_timeline,
            replay_frames,
            background_path,
            background_image,
            skin_assets,
        })
    }

    fn from_autoplay_inputs(
        beatmap: &Path,
        skin: Option<&Path>,
        mods: i32,
    ) -> Result<Self, String> {
        let resolved_inputs = assets::resolve_beatmap_only(beatmap, skin)?;
        let beatmap = apply_gameplay_mods(parse_beatmap(&resolved_inputs.beatmap_path)?, mods);
        let replay_metadata = autoplay_replay_metadata(&beatmap, mods);
        let replay_frames = Vec::new();
        let replay_visual_timeline =
            ReplayVisualTimeline::new(&beatmap, &replay_metadata, &replay_frames);
        let background_path = resolve_background_path(&resolved_inputs.beatmap_dir, &beatmap);
        let background_image = background_path
            .as_deref()
            .and_then(|path| load_background(path).ok());
        let skin_assets = resolved_inputs
            .skin_dir
            .as_deref()
            .map(load_skin_assets)
            .unwrap_or_default();

        Ok(Self {
            beatmap_path: resolved_inputs.beatmap_path,
            beatmap_dir: resolved_inputs.beatmap_dir,
            skin_dir: resolved_inputs.skin_dir,
            beatmap,
            replay_visual_timeline,
            replay_frames,
            background_path,
            background_image,
            skin_assets,
        })
    }
}

fn autoplay_replay_metadata(beatmap: &Beatmap, mods: i32) -> ReplayMetadata {
    let object_count = beatmap.hit_objects.len().min(usize::from(u16::MAX)) as u16;
    ReplayMetadata {
        game_mode: 0,
        game_version: 0,
        beatmap_md5: String::new(),
        player_name: "auto-play".to_string(),
        replay_md5: String::new(),
        count_300: object_count,
        count_100: 0,
        count_50: 0,
        count_geki: 0,
        count_katu: 0,
        count_miss: 0,
        score: 1_000_000,
        max_combo: object_count,
        perfect: true,
        mods,
        life_bar_graph: String::new(),
        timestamp: 0,
        replay_data_length: 0,
        replay_data: Vec::new(),
    }
}

fn apply_gameplay_mods(mut beatmap: Beatmap, mods: i32) -> Beatmap {
    if has_easy(mods) {
        beatmap.hp_drain_rate *= 0.5;
        beatmap.circle_size *= 0.5;
        beatmap.overall_difficulty *= 0.5;
        beatmap.approach_rate *= 0.5;
    }

    if has_hard_rock(mods) {
        beatmap.hp_drain_rate = (beatmap.hp_drain_rate * 1.4).min(10.0);
        beatmap.circle_size = (beatmap.circle_size * 1.3).min(10.0);
        beatmap.overall_difficulty = (beatmap.overall_difficulty * 1.4).min(10.0);
        beatmap.approach_rate = (beatmap.approach_rate * 1.4).min(10.0);
        for object in &mut beatmap.hit_objects {
            object.y = OSU_PLAYFIELD_HEIGHT as i32 - object.y;
            object.stacked_y = OSU_PLAYFIELD_HEIGHT - object.stacked_y;
            if let HitObjectKind::Slider { curve, .. } = &mut object.kind {
                *curve = mirror_slider_curve(curve);
            }
        }
    }

    beatmap
}

fn mirror_slider_curve(curve: &str) -> String {
    let mut parts = curve.split('|');
    let Some(kind) = parts.next() else {
        return curve.to_string();
    };

    let mut mirrored = String::from(kind);
    for point in parts {
        if let Some((x, y)) = point.split_once(':')
            && let Ok(parsed_y) = y.parse::<i32>()
        {
            let mirrored_y = OSU_PLAYFIELD_HEIGHT as i32 - parsed_y;
            mirrored.push('|');
            mirrored.push_str(x);
            mirrored.push(':');
            mirrored.push_str(&mirrored_y.to_string());
            continue;
        }
        mirrored.push('|');
        mirrored.push_str(point);
    }
    mirrored
}

#[derive(Debug, Clone, Copy)]
struct PreviewStats {
    visible_object_count: usize,
    visible_slider_body_count: usize,
    background_loaded: bool,
}

#[derive(Debug, Clone)]
struct ReplayVisualTimeline {
    judgements: Vec<VisualJudgement>,
    final_score: u32,
    final_accuracy: f64,
    player_name: String,
    mods: i32,
    first_time: i32,
    last_time: i32,
}

#[derive(Debug, Clone, Copy)]
struct VisualJudgement {
    object_index: usize,
    time: i32,
    result: JudgementResult,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JudgementResult {
    Hit300,
    Hit100,
    Hit50,
    Miss,
}

#[derive(Debug, Clone, Copy)]
struct ReplayVisualState {
    score: u32,
    accuracy: f64,
    combo: u32,
    health: f64,
}

impl ReplayVisualTimeline {
    fn new(
        beatmap: &Beatmap,
        replay_metadata: &ReplayMetadata,
        replay_frames: &[ReplayFrame],
    ) -> Self {
        let click_events = ReplayClickEvents::new(replay_frames);
        let hit_windows = HitWindows::from_od(beatmap.overall_difficulty);
        let radius = osu_circle_radius(beatmap.circle_size);
        let object_count = beatmap.hit_objects.len();
        let candidates = judgement_candidates(beatmap, &click_events, hit_windows, radius);
        let mut results = vec![JudgementResult::Hit300; object_count];
        assign_ranked_judgements(
            &mut results,
            &candidates,
            usize::from(replay_metadata.count_miss),
            JudgementResult::Miss,
        );
        assign_ranked_judgements(
            &mut results,
            &candidates,
            usize::from(replay_metadata.count_50),
            JudgementResult::Hit50,
        );
        assign_ranked_judgements(
            &mut results,
            &candidates,
            usize::from(replay_metadata.count_100),
            JudgementResult::Hit100,
        );

        let mut judgements = Vec::with_capacity(object_count);

        for (index, object) in beatmap.hit_objects.iter().enumerate() {
            let result = results
                .get(index)
                .copied()
                .unwrap_or(JudgementResult::Hit300);

            judgements.push(VisualJudgement {
                object_index: index,
                time: judgement_display_time(object, result),
                result,
            });
        }

        let first_time = beatmap
            .hit_objects
            .first()
            .map(|object| object.time)
            .unwrap_or(0);
        let last_time = beatmap.last_object_end_time().unwrap_or(first_time + 1);
        Self {
            judgements,
            final_score: replay_metadata.score.max(0) as u32,
            final_accuracy: replay_accuracy(replay_metadata),
            player_name: replay_metadata.player_name.clone(),
            mods: replay_metadata.mods,
            first_time,
            last_time,
        }
    }

    fn state_at(&self, time_ms: i32) -> ReplayVisualState {
        let passed = self
            .judgements
            .partition_point(|judgement| judgement.time <= time_ms);
        let mut combo = 0_u32;
        let mut max_combo = 0_u32;
        let mut health = 0.78_f64;
        let mut judged_count = 0_u32;
        let mut accuracy_points = 0_u32;

        for judgement in self.judgements.iter().take(passed) {
            judged_count += 1;
            match judgement.result {
                JudgementResult::Hit300 => {
                    combo += 1;
                    health += 0.012;
                    accuracy_points += 300;
                }
                JudgementResult::Hit100 => {
                    combo += 1;
                    health += 0.004;
                    accuracy_points += 100;
                }
                JudgementResult::Hit50 => {
                    combo += 1;
                    health -= 0.01;
                    accuracy_points += 50;
                }
                JudgementResult::Miss => {
                    combo = 0;
                    health -= 0.08;
                }
            }
            max_combo = max_combo.max(combo);
            health = health.clamp(0.05, 1.0);
        }

        let progress = self.progress_at(time_ms);
        let score = (f64::from(self.final_score) * progress).round() as u32;
        let accuracy = if passed >= self.judgements.len() {
            self.final_accuracy
        } else if judged_count == 0 {
            100.0
        } else {
            f64::from(accuracy_points) * 100.0 / (f64::from(judged_count) * 300.0)
        };
        ReplayVisualState {
            score,
            accuracy,
            combo,
            health,
        }
    }

    fn recent_judgements(&self, time_ms: i32, window_ms: i32) -> &[VisualJudgement] {
        let start_time = time_ms - window_ms;
        let start = self
            .judgements
            .partition_point(|judgement| judgement.time < start_time);
        let end = self
            .judgements
            .partition_point(|judgement| judgement.time <= time_ms);
        &self.judgements[start..end]
    }

    fn judgement_for_object(&self, object_index: usize) -> Option<JudgementResult> {
        self.judgements
            .iter()
            .find(|judgement| judgement.object_index == object_index)
            .map(|judgement| judgement.result)
    }

    fn progress_at(&self, time_ms: i32) -> f64 {
        (f64::from(time_ms - self.first_time)
            / f64::from((self.last_time - self.first_time).max(1)))
        .clamp(0.0, 1.0)
    }

    fn mods(&self) -> i32 {
        self.mods
    }
}

fn replay_accuracy(replay_metadata: &ReplayMetadata) -> f64 {
    let total = u32::from(replay_metadata.count_300)
        + u32::from(replay_metadata.count_100)
        + u32::from(replay_metadata.count_50)
        + u32::from(replay_metadata.count_miss);
    if total == 0 {
        return 100.0;
    }
    let weighted = u32::from(replay_metadata.count_300) * 300
        + u32::from(replay_metadata.count_100) * 100
        + u32::from(replay_metadata.count_50) * 50;
    weighted as f64 * 100.0 / (total as f64 * 300.0)
}

fn distributed_object_index(rank: usize, total: usize, object_count: usize) -> usize {
    if total == 0 || object_count == 0 {
        return 0;
    }
    ((rank * object_count + total / 2) / total).min(object_count - 1)
}

fn judgement_display_time(object: &HitObject, result: JudgementResult) -> i32 {
    if result == JudgementResult::Miss {
        object.time
    } else {
        object.end_time
    }
}

fn judgement_candidates(
    beatmap: &Beatmap,
    click_events: &ReplayClickEvents,
    hit_windows: HitWindows,
    radius: f64,
) -> Vec<JudgementCandidate> {
    let object_count = beatmap.hit_objects.len();
    let mut candidates: Vec<JudgementCandidate> = beatmap
        .hit_objects
        .iter()
        .enumerate()
        .map(|(object_index, object)| JudgementCandidate {
            object_index,
            penalty: judgement_penalty(object, click_events, hit_windows, radius),
            fallback_order: distributed_object_index(object_index + 1, object_count, object_count),
        })
        .collect();

    candidates.sort_by(|a, b| {
        b.penalty
            .total_cmp(&a.penalty)
            .then_with(|| a.fallback_order.cmp(&b.fallback_order))
    });
    candidates
}

#[derive(Debug, Clone, Copy)]
struct JudgementCandidate {
    object_index: usize,
    penalty: f64,
    fallback_order: usize,
}

fn assign_ranked_judgements(
    results: &mut [JudgementResult],
    candidates: &[JudgementCandidate],
    count: usize,
    result: JudgementResult,
) {
    let mut assigned = 0_usize;
    for candidate in candidates {
        if assigned >= count {
            break;
        }
        let Some(slot) = results.get_mut(candidate.object_index) else {
            continue;
        };
        if *slot != JudgementResult::Hit300 {
            continue;
        }
        *slot = result;
        assigned += 1;
    }
}

fn judgement_penalty(
    object: &HitObject,
    click_events: &ReplayClickEvents,
    hit_windows: HitWindows,
    radius: f64,
) -> f64 {
    let Some(click) = click_events.nearest(object.time, hit_windows.hit50) else {
        return 8.0;
    };
    let cursor_distance = distance((object.stacked_x, object.stacked_y), (click.x, click.y));
    let delta = (click.time - object.time).abs();
    let timing_penalty = f64::from(delta) / f64::from(hit_windows.hit50.max(1));
    let distance_penalty = cursor_distance / (radius * 1.38).max(1.0);
    timing_penalty + distance_penalty * 1.35
}

#[derive(Debug, Clone)]
pub(crate) struct ReplayClickEvents {
    events: Vec<ReplayClickEvent>,
}

#[derive(Debug, Clone, Copy)]
struct ReplayClickEvent {
    time: i32,
    x: f64,
    y: f64,
}

impl ReplayClickEvents {
    pub(crate) fn new(replay_frames: &[ReplayFrame]) -> Self {
        let mut events = Vec::new();
        let mut previous_keys = 0_i32;
        for frame in replay_frames {
            let newly_pressed = newly_pressed_action_keys(previous_keys, frame.keys);
            if newly_pressed != 0 {
                events.push(ReplayClickEvent {
                    time: frame.time,
                    x: frame.x,
                    y: frame.y,
                });
            }
            previous_keys = frame.keys;
        }
        Self { events }
    }

    fn nearest(&self, time: i32, window: i32) -> Option<ReplayClickEvent> {
        let start = self
            .events
            .partition_point(|event| event.time < time - window);
        let end = self
            .events
            .partition_point(|event| event.time <= time + window);
        self.events[start..end]
            .iter()
            .min_by_key(|event| (event.time - time).abs())
            .copied()
    }

    pub(crate) fn nearest_time(&self, time: i32, window: i32) -> Option<i32> {
        self.nearest(time, window).map(|event| event.time)
    }
}

fn action_key_mask(keys: i32) -> i32 {
    keys & 0b1111
}

fn newly_pressed_action_keys(previous_keys: i32, current_keys: i32) -> i32 {
    action_key_mask(current_keys) & !action_key_mask(previous_keys)
}

#[derive(Debug, Clone, Copy)]
struct HitWindows {
    hit50: i32,
}

impl HitWindows {
    fn from_od(overall_difficulty: f64) -> Self {
        let od = overall_difficulty.clamp(0.0, 10.0);
        Self {
            hit50: (200.0 - 10.0 * od).round() as i32,
        }
    }
}

pub(crate) fn replay_hit_window_ms(beatmap: &Beatmap) -> i32 {
    HitWindows::from_od(beatmap.overall_difficulty).hit50
}

fn render_preview_png(
    output: &Path,
    beatmap: &Beatmap,
    replay_visual_timeline: &ReplayVisualTimeline,
    background: Option<&DynamicImage>,
    skin_assets: &PreparedSkinAssets,
    prepared_hit_objects: &PreparedHitObjects,
    replay_frames: &[ReplayFrame],
    cursor: Option<SampledCursor>,
    cursor_trail: Option<&[PreparedCursorTrailPoint]>,
    time_ms: i32,
    width: u32,
    height: u32,
) -> Result<PreviewStats, String> {
    let (base_canvas, background_loaded) = build_base_canvas(width, height, background)?;
    let active_indices = active_indices_for_time(
        &beatmap.hit_objects,
        time_ms,
        approach_preempt_ms(beatmap.approach_rate),
    );
    render_preview_png_from_base(
        output,
        &base_canvas,
        background_loaded,
        beatmap,
        replay_visual_timeline,
        &active_indices,
        skin_assets,
        prepared_hit_objects,
        replay_frames,
        cursor,
        cursor_trail,
        time_ms,
        width,
        height,
    )
}

fn build_base_canvas(
    width: u32,
    height: u32,
    background: Option<&DynamicImage>,
) -> Result<(Canvas, bool), String> {
    let mut canvas = Canvas::new(width, height)?;
    canvas.clear(Color::rgb(18, 20, 24));
    let background_loaded = match background {
        Some(image) => {
            canvas.draw_cover_image(&image, 0.42);
            true
        }
        None => {
            draw_background_placeholder(&mut canvas);
            false
        }
    };

    let transform = PlayfieldTransform::new(width, height);
    draw_playfield(&mut canvas, transform);
    Ok((canvas, background_loaded))
}

fn render_preview_png_from_base(
    output: &Path,
    base_canvas: &Canvas,
    background_loaded: bool,
    beatmap: &Beatmap,
    replay_visual_timeline: &ReplayVisualTimeline,
    active_indices: &[usize],
    skin_assets: &PreparedSkinAssets,
    prepared_hit_objects: &PreparedHitObjects,
    replay_frames: &[ReplayFrame],
    cursor: Option<SampledCursor>,
    cursor_trail: Option<&[PreparedCursorTrailPoint]>,
    time_ms: i32,
    width: u32,
    height: u32,
) -> Result<PreviewStats, String> {
    let (canvas, preview) = render_preview_canvas_from_base(
        base_canvas,
        background_loaded,
        beatmap,
        replay_visual_timeline,
        active_indices,
        skin_assets,
        prepared_hit_objects,
        replay_frames,
        cursor,
        cursor_trail,
        time_ms,
        width,
        height,
    );
    canvas.write_png(output)?;
    Ok(preview)
}

fn render_preview_canvas_from_base(
    base_canvas: &Canvas,
    background_loaded: bool,
    beatmap: &Beatmap,
    replay_visual_timeline: &ReplayVisualTimeline,
    active_indices: &[usize],
    skin_assets: &PreparedSkinAssets,
    prepared_hit_objects: &PreparedHitObjects,
    replay_frames: &[ReplayFrame],
    cursor: Option<SampledCursor>,
    cursor_trail: Option<&[PreparedCursorTrailPoint]>,
    time_ms: i32,
    width: u32,
    height: u32,
) -> (Canvas, PreviewStats) {
    let mut canvas = base_canvas.clone();
    let preview = draw_preview_canvas(
        &mut canvas,
        background_loaded,
        beatmap,
        replay_visual_timeline,
        active_indices,
        skin_assets,
        prepared_hit_objects,
        replay_frames,
        cursor,
        cursor_trail,
        time_ms,
        width,
        height,
    );
    (canvas, preview)
}

fn render_preview_canvas_into(
    canvas: &mut Canvas,
    base_canvas: &Canvas,
    background_loaded: bool,
    beatmap: &Beatmap,
    replay_visual_timeline: &ReplayVisualTimeline,
    active_indices: &[usize],
    skin_assets: &PreparedSkinAssets,
    prepared_hit_objects: &PreparedHitObjects,
    replay_frames: &[ReplayFrame],
    cursor: Option<SampledCursor>,
    cursor_trail: Option<&[PreparedCursorTrailPoint]>,
    time_ms: i32,
    width: u32,
    height: u32,
) -> PreviewStats {
    canvas.copy_from(base_canvas);
    draw_preview_canvas(
        canvas,
        background_loaded,
        beatmap,
        replay_visual_timeline,
        active_indices,
        skin_assets,
        prepared_hit_objects,
        replay_frames,
        cursor,
        cursor_trail,
        time_ms,
        width,
        height,
    )
}

fn draw_preview_canvas(
    canvas: &mut Canvas,
    background_loaded: bool,
    beatmap: &Beatmap,
    replay_visual_timeline: &ReplayVisualTimeline,
    active_indices: &[usize],
    skin_assets: &PreparedSkinAssets,
    prepared_hit_objects: &PreparedHitObjects,
    replay_frames: &[ReplayFrame],
    cursor: Option<SampledCursor>,
    cursor_trail: Option<&[PreparedCursorTrailPoint]>,
    time_ms: i32,
    width: u32,
    height: u32,
) -> PreviewStats {
    let transform = PlayfieldTransform::new(width, height);
    let mods = replay_visual_timeline.mods();

    if !has_hidden(mods) {
        draw_follow_points(
            canvas,
            beatmap,
            active_indices,
            prepared_hit_objects,
            skin_assets,
            time_ms,
        );
    }

    let mut visible_object_count = 0;
    let mut visible_slider_body_count = 0;
    for &object_index in active_indices {
        let object = &beatmap.hit_objects[object_index];
        if !should_draw_hit_object(object, time_ms, mods) {
            continue;
        }
        let prepared_object = &prepared_hit_objects.objects[object_index];
        let result = draw_hit_object(
            canvas,
            transform,
            skin_assets,
            beatmap,
            mods,
            object,
            prepared_object,
            time_ms,
        );
        if result.visible {
            visible_object_count += 1;
        }
        if result.slider_body_visible {
            visible_slider_body_count += 1;
        }
    }

    if let Some(cursor) = cursor {
        if DRAW_CURSOR_TRAIL && should_draw_cursor_trail(beatmap, time_ms, mods) {
            if let Some(cursor_trail) = cursor_trail {
                draw_prepared_cursor_trail(canvas, cursor_trail);
            } else {
                draw_cursor_trail(
                    canvas,
                    transform,
                    skin_assets,
                    beatmap,
                    replay_frames,
                    mods,
                    time_ms,
                );
            }
        }
        let (x, y) = transform.map(cursor.x, cursor.y);
        if !draw_cursor_asset(canvas, skin_assets, x, y) {
            canvas.fill_circle(x, y, 16.0, Color::rgba(255, 80, 120, 210));
            canvas.stroke_circle(x, y, 24.0, 3.0, Color::rgba(255, 255, 255, 220));
        }
    }

    draw_hit_bursts(
        canvas,
        replay_visual_timeline,
        prepared_hit_objects,
        beatmap,
        skin_assets,
        time_ms,
        mods,
    );
    draw_flashlight_overlay(
        canvas,
        transform,
        cursor,
        replay_visual_timeline,
        time_ms,
        mods,
    );
    draw_hud(
        canvas,
        replay_visual_timeline,
        skin_assets,
        cursor,
        time_ms,
        width,
        height,
    );

    PreviewStats {
        visible_object_count,
        visible_slider_body_count,
        background_loaded,
    }
}

fn draw_cursor_trail(
    canvas: &mut Canvas,
    transform: PlayfieldTransform,
    skin_assets: &PreparedSkinAssets,
    beatmap: &Beatmap,
    replay_frames: &[ReplayFrame],
    mods: i32,
    time_ms: i32,
) {
    let start_time = (time_ms - CURSOR_TRAIL_MS).max(0);
    let point_count = (((time_ms - start_time) / 20) + 1).max(1) as usize;
    let mut sample_time = start_time;
    let mut index = 0_usize;
    while sample_time <= time_ms {
        if !should_draw_cursor_trail_sample(beatmap, sample_time, mods) {
            sample_time += 20;
            index += 1;
            continue;
        }
        let Some(point) = sample_cursor_for_mods(beatmap, replay_frames, sample_time, mods) else {
            sample_time += 20;
            index += 1;
            continue;
        };
        let t = (index + 1) as f64 / point_count as f64;
        let (x, y) = transform.map(point.x, point.y);
        let alpha = (28.0 + 95.0 * t) as u8;
        if let Some(cursor_trail) = skin_assets.cursor_trail.as_ref() {
            canvas.draw_centered_image_native(cursor_trail, x, y, alpha);
        } else {
            canvas.fill_circle(x, y, 3.0 + 5.0 * t, Color::rgba(255, 255, 255, alpha));
        }
        sample_time += 20;
        index += 1;
    }
}

fn draw_follow_points(
    canvas: &mut Canvas,
    beatmap: &Beatmap,
    _active_indices: &[usize],
    prepared_hit_objects: &PreparedHitObjects,
    skin_assets: &PreparedSkinAssets,
    time_ms: i32,
) {
    let preempt_ms = approach_preempt_ms(beatmap.approach_rate);
    let visible_start = time_ms - preempt_ms;
    let visible_end = time_ms + preempt_ms;
    let start_index = beatmap
        .hit_objects
        .partition_point(|object| object.end_time < visible_start);

    for first_index in start_index..beatmap.hit_objects.len().saturating_sub(1) {
        let second_index = first_index + 1;
        let first = &beatmap.hit_objects[first_index];
        let second = &beatmap.hit_objects[second_index];
        if first.time > visible_end {
            break;
        }
        let gap_ms = second.time - first.end_time;
        if second.new_combo || !(80..=950).contains(&gap_ms) {
            continue;
        }
        let first_prepared = &prepared_hit_objects.objects[first_index];
        let second_prepared = &prepared_hit_objects.objects[second_index];
        let start = object_exit_point(first_prepared, first);
        let end = (second_prepared.screen_x, second_prepared.screen_y);
        let gap = distance(start, end);
        if gap < 32.0 {
            continue;
        }

        let intro_start = first.time - (preempt_ms / 2).min(450);
        let outro_end = second.time;
        if time_ms < intro_start || time_ms > outro_end {
            continue;
        }
        let fade_in = (f64::from(time_ms - intro_start) / 140.0).clamp(0.0, 1.0);
        let fade_out = (f64::from(outro_end - time_ms) / 180.0).clamp(0.0, 1.0);
        let alpha = (fade_in.min(fade_out) * 220.0) as u8;
        if alpha == 0 {
            continue;
        }

        let point_count = ((gap / 46.0).floor() as usize).clamp(1, 10);
        let travel = ((f64::from(time_ms - intro_start)
            / f64::from((outro_end - intro_start).max(1)))
        .clamp(0.0, 1.0)
            * 0.24)
            .min(0.18);
        for step in 1..=point_count {
            let base_t = step as f64 / (point_count + 1) as f64;
            let t = (base_t + travel).min(0.94);
            let x = lerp(start.0, end.0, t);
            let y = lerp(start.1, end.1, t);
            let edge_fade = (1.0 - (base_t - 0.5).abs() * 1.3).clamp(0.38, 1.0);
            let point_alpha = (f64::from(alpha) * edge_fade) as u8;
            if let Some(follow_point) = skin_assets.follow_point.as_ref() {
                canvas.draw_centered_image_native(follow_point, x, y, point_alpha);
            } else {
                canvas.fill_circle(x, y, 7.5, Color::rgba(255, 255, 255, point_alpha / 5));
                canvas.fill_circle(x, y, 4.1, Color::rgba(255, 255, 255, point_alpha));
            }
        }
    }
}

fn object_exit_point(prepared_object: &PreparedHitObject, object: &HitObject) -> (f64, f64) {
    match object.kind {
        HitObjectKind::Slider { repeat_count, .. } if repeat_count % 2 == 1 => prepared_object
            .slider_screen_points
            .last()
            .copied()
            .unwrap_or((prepared_object.screen_x, prepared_object.screen_y)),
        _ => (prepared_object.screen_x, prepared_object.screen_y),
    }
}

fn sample_cursor_for_mods(
    beatmap: &Beatmap,
    replay_frames: &[ReplayFrame],
    time_ms: i32,
    mods: i32,
) -> Option<SampledCursor> {
    let base = sample_cursor_at(replay_frames, time_ms);
    if has_spun_out(mods)
        && let Some(spinner) = active_spinner_at(&beatmap.hit_objects, time_ms)
    {
        return Some(spun_out_cursor(spinner, time_ms, base));
    }
    if mods & (MOD_AUTOPLAY | MOD_AUTOPILOT) != 0
        && let Some(cursor) = auto_cursor_at(beatmap, time_ms, mods, base)
    {
        return Some(cursor);
    }
    base
}

fn active_spinner_at(hit_objects: &[HitObject], time_ms: i32) -> Option<&HitObject> {
    hit_objects.iter().find(|object| {
        matches!(object.kind, HitObjectKind::Spinner)
            && object.time <= time_ms
            && time_ms <= object.end_time
    })
}

fn spun_out_cursor(
    spinner: &HitObject,
    time_ms: i32,
    base: Option<SampledCursor>,
) -> SampledCursor {
    let elapsed_ms = time_ms.saturating_sub(spinner.time).max(0);
    let angle = f64::from(elapsed_ms) / 360.0 * std::f64::consts::TAU;
    let radius = 96.0;
    SampledCursor {
        x: OSU_PLAYFIELD_WIDTH / 2.0 + angle.cos() * radius,
        y: OSU_PLAYFIELD_HEIGHT / 2.0 + angle.sin() * radius,
        keys: base.map(|cursor| cursor.keys).unwrap_or(0),
    }
}

fn auto_cursor_at(
    beatmap: &Beatmap,
    time_ms: i32,
    mods: i32,
    base: Option<SampledCursor>,
) -> Option<SampledCursor> {
    if beatmap.hit_objects.is_empty() {
        return base;
    }

    let next_index = beatmap
        .hit_objects
        .partition_point(|object| object.time <= time_ms);
    if next_index > 0 {
        let current = &beatmap.hit_objects[next_index - 1];
        if time_ms <= current.end_time {
            let (x, y) = object_cursor_position(current, time_ms);
            return Some(SampledCursor {
                x,
                y,
                keys: auto_cursor_keys(beatmap, time_ms, mods, base),
            });
        }
    }

    let next = beatmap
        .hit_objects
        .get(next_index)
        .or_else(|| beatmap.hit_objects.last())?;
    let (target_x, target_y) = object_cursor_position(next, next.time);
    if next_index == 0 {
        return Some(SampledCursor {
            x: target_x,
            y: target_y,
            keys: auto_cursor_keys(beatmap, time_ms, mods, base),
        });
    }

    let previous = &beatmap.hit_objects[next_index - 1];
    let (start_x, start_y) = object_cursor_position(previous, previous.end_time);
    let start_time = previous.end_time;
    let travel_ms = (next.time - start_time).max(1);
    let progress = (f64::from(time_ms - start_time) / f64::from(travel_ms)).clamp(0.0, 1.0);
    let smooth = progress * progress * (3.0 - 2.0 * progress);
    Some(SampledCursor {
        x: lerp(start_x, target_x, smooth),
        y: lerp(start_y, target_y, smooth),
        keys: auto_cursor_keys(beatmap, time_ms, mods, base),
    })
}

fn object_cursor_position(object: &HitObject, time_ms: i32) -> (f64, f64) {
    match &object.kind {
        HitObjectKind::Slider {
            curve,
            repeat_count,
            ..
        } => {
            let points = slider_points(object, curve);
            if points.len() < 2 || time_ms <= object.time {
                return (object.stacked_x, object.stacked_y);
            }
            let span = (object.end_time - object.time).max(1);
            let repeats = (*repeat_count).max(1);
            let repeat_span = span as f64 / f64::from(repeats);
            let elapsed = (time_ms - object.time).clamp(0, span) as f64;
            let repeat_index = (elapsed / repeat_span).floor().min(f64::from(repeats - 1)) as i32;
            let mut progress = (elapsed - repeat_span * f64::from(repeat_index)) / repeat_span;
            if repeat_index % 2 == 1 {
                progress = 1.0 - progress;
            }
            point_along_polyline(&points, progress)
        }
        HitObjectKind::Spinner => {
            let cursor = spun_out_cursor(object, time_ms, None);
            (cursor.x, cursor.y)
        }
        HitObjectKind::Circle | HitObjectKind::Hold | HitObjectKind::Unknown => {
            (object.stacked_x, object.stacked_y)
        }
    }
}

fn auto_cursor_keys(
    beatmap: &Beatmap,
    time_ms: i32,
    mods: i32,
    base: Option<SampledCursor>,
) -> i32 {
    if mods & MOD_AUTOPLAY == 0 {
        return base.map(|cursor| cursor.keys).unwrap_or(0);
    }

    let active = beatmap.hit_objects.iter().any(|object| match object.kind {
        HitObjectKind::Circle | HitObjectKind::Unknown => (time_ms - object.time).abs() <= 35,
        HitObjectKind::Slider { .. } | HitObjectKind::Spinner | HitObjectKind::Hold => {
            object.time <= time_ms && time_ms <= object.end_time
        }
    });
    if active { 1 } else { 0 }
}

fn draw_flashlight_overlay(
    canvas: &mut Canvas,
    transform: PlayfieldTransform,
    cursor: Option<SampledCursor>,
    replay_visual_timeline: &ReplayVisualTimeline,
    time_ms: i32,
    mods: i32,
) {
    if !has_flashlight(mods) {
        return;
    }

    let center = cursor
        .map(|cursor| transform.map(cursor.x, cursor.y))
        .unwrap_or_else(|| transform.map(OSU_PLAYFIELD_WIDTH / 2.0, OSU_PLAYFIELD_HEIGHT / 2.0));
    let combo = replay_visual_timeline.state_at(time_ms).combo;
    let radius = flashlight_radius(combo) * transform.scale;
    let softness = 62.0 * transform.scale;
    canvas.darken_outside_soft_circle(center.0, center.1, radius, radius + softness, 0.12);
}

fn flashlight_radius(combo: u32) -> f64 {
    match combo {
        200.. => 86.0,
        100.. => 106.0,
        _ => 128.0,
    }
}

fn draw_hud(
    canvas: &mut Canvas,
    replay_visual_timeline: &ReplayVisualTimeline,
    skin_assets: &PreparedSkinAssets,
    cursor: Option<SampledCursor>,
    time_ms: i32,
    width: u32,
    height: u32,
) {
    let state = replay_visual_timeline.state_at(time_ms);
    let hud_scale = hud_scale(width, height);
    let margin = 22.0 * hud_scale;
    draw_score_text(
        canvas,
        skin_assets,
        &format!("{:08}", state.score),
        width as f64 - margin,
        margin,
        TextAlign::Right,
        hud_scale,
        255,
    );

    draw_score_text(
        canvas,
        skin_assets,
        &format!("{:05.2}%", state.accuracy),
        width as f64 - margin,
        58.0 * hud_scale,
        TextAlign::Right,
        hud_scale,
        220,
    );
    let player_text_scale = pixel_text_scale(3, hud_scale);
    draw_pixel_text(
        canvas,
        &replay_visual_timeline.player_name,
        width as f64 - margin,
        120.0 * hud_scale,
        TextAlign::Right,
        player_text_scale,
        Color::rgba(0, 0, 0, 120),
    );
    draw_pixel_text(
        canvas,
        &replay_visual_timeline.player_name,
        width as f64 - 24.0 * hud_scale,
        118.0 * hud_scale,
        TextAlign::Right,
        player_text_scale,
        Color::rgba(235, 235, 235, 205),
    );
    draw_mod_icons(
        canvas,
        skin_assets,
        replay_visual_timeline.mods,
        width as f64 - margin,
        158.0 * hud_scale,
        hud_scale,
    );

    draw_score_text(
        canvas,
        skin_assets,
        &format!("{}x", state.combo),
        24.0 * hud_scale,
        height as f64 - 70.0 * hud_scale,
        TextAlign::Left,
        hud_scale,
        235,
    );

    draw_scorebar(canvas, skin_assets, state.health, width, hud_scale);
    draw_key_overlay(
        canvas,
        skin_assets,
        cursor.map(|cursor| cursor.keys).unwrap_or(0),
        width,
        height,
        hud_scale,
    );
}

fn draw_mod_icons(
    canvas: &mut Canvas,
    skin_assets: &PreparedSkinAssets,
    mods: i32,
    right_x: f64,
    y: f64,
    hud_scale: f64,
) {
    let mods = std::env::var("OSU_RENDER_DEBUG_MODS")
        .ok()
        .and_then(|value| value.parse::<i32>().ok())
        .unwrap_or(mods);
    let active_mods = active_mod_icons(skin_assets, mods);
    if active_mods.is_empty() {
        return;
    }

    let spacing = 46.0 * hud_scale;
    let total_width = spacing * active_mods.len().saturating_sub(1) as f64;
    let mut x = right_x - total_width;
    for icon in active_mods {
        draw_mod_badge_background(canvas, x, y, icon.color.with_alpha(218), 0.46 * hud_scale);
        draw_mod_text_badge(canvas, icon.acronym, x, y - 7.0 * hud_scale, hud_scale);
        x += spacing;
    }
}

fn active_mod_icons<'a>(skin_assets: &'a PreparedSkinAssets, mods: i32) -> Vec<&'a ModIconAsset> {
    let normalized_mods = display_mods(mods);
    skin_assets
        .mod_icons
        .iter()
        .filter(|icon| normalized_mods & icon.bit != 0)
        .collect()
}

fn draw_mod_text_badge(canvas: &mut Canvas, acronym: &str, x: f64, y: f64, hud_scale: f64) {
    draw_pixel_text(
        canvas,
        acronym,
        x,
        y,
        TextAlign::Center,
        pixel_text_scale(3, hud_scale),
        Color::rgba(255, 255, 255, 238),
    );
}

fn draw_mod_badge_background(canvas: &mut Canvas, x: f64, y: f64, color: Color, scale: f64) {
    let points = official_mod_badge_points(x, y, scale);
    canvas.fill_polygon(&points, Color::rgba(0, 0, 0, 96));
    canvas.fill_polygon(&points, color);
    canvas.stroke_polyline_closed(&points, 1.5, Color::rgba(255, 255, 255, 58));
}

fn official_mod_badge_points(x: f64, y: f64, scale: f64) -> Vec<(f64, f64)> {
    let source = [
        (25.57, 0.0),
        (74.43, 0.0),
        (79.9, 0.75),
        (84.9, 5.43),
        (98.27, 28.53),
        (100.0, 35.0),
        (98.27, 41.45),
        (84.16, 65.53),
        (78.06, 69.46),
        (74.43, 70.0),
        (25.57, 70.0),
        (21.94, 69.47),
        (15.84, 65.54),
        (1.73, 41.45),
        (0.0, 35.0),
        (1.73, 28.53),
        (15.84, 4.46),
        (21.94, 0.53),
    ];
    source
        .iter()
        .map(|&(px, py)| (x + (px - 50.0) * scale, y + (py - 35.0) * scale))
        .collect()
}

#[derive(Debug, Clone, Copy)]
enum TextAlign {
    Left,
    Center,
    Right,
}

fn draw_score_text(
    canvas: &mut Canvas,
    skin_assets: &PreparedSkinAssets,
    text: &str,
    x: f64,
    y: f64,
    align: TextAlign,
    hud_scale: f64,
    alpha: u8,
) {
    let glyphs: Vec<Option<&RgbaImage>> = text
        .chars()
        .map(|ch| score_glyph(skin_assets, ch))
        .collect();
    let width: f64 = glyphs
        .iter()
        .map(|glyph| {
            glyph
                .map(|image| image.width() as f64)
                .unwrap_or(16.0 * hud_scale)
        })
        .sum();
    let mut draw_x = match align {
        TextAlign::Left => x,
        TextAlign::Center => x - width / 2.0,
        TextAlign::Right => x - width,
    };
    for glyph in glyphs {
        if let Some(image) = glyph {
            canvas.draw_image_top_left(image, draw_x, y, alpha);
            draw_x += image.width() as f64;
        } else {
            draw_x += 16.0 * hud_scale;
        }
    }
}

fn score_glyph(skin_assets: &PreparedSkinAssets, ch: char) -> Option<&RgbaImage> {
    match ch {
        '0'..='9' => skin_assets
            .score_digits
            .get(ch as usize - '0' as usize)
            .and_then(Option::as_ref),
        'x' | 'X' => skin_assets.score_x.as_ref(),
        '%' => skin_assets.score_percent.as_ref(),
        '.' => skin_assets.score_dot.as_ref(),
        _ => None,
    }
}

fn draw_pixel_text(
    canvas: &mut Canvas,
    text: &str,
    x: f64,
    y: f64,
    align: TextAlign,
    scale: i32,
    color: Color,
) {
    let scale = scale.max(1);
    let width = pixel_text_width(text, scale);
    let mut draw_x = match align {
        TextAlign::Left => x as i32,
        TextAlign::Center => x as i32 - width / 2,
        TextAlign::Right => x as i32 - width,
    };

    for ch in text.chars().take(32) {
        draw_pixel_char(canvas, ch, draw_x, y as i32, scale, color);
        draw_x += 6 * scale;
    }
}

fn pixel_text_width(text: &str, scale: i32) -> i32 {
    let glyph_count = text.chars().take(32).count() as i32;
    if glyph_count == 0 {
        0
    } else {
        (glyph_count * 6 - 1) * scale
    }
}

fn pixel_text_scale(base_scale: i32, hud_scale: f64) -> i32 {
    (f64::from(base_scale) * hud_scale).round().max(1.0) as i32
}

fn draw_pixel_char(canvas: &mut Canvas, ch: char, x: i32, y: i32, scale: i32, color: Color) {
    for (row_index, row) in pixel_glyph(ch).iter().enumerate() {
        for (col_index, pixel) in row.as_bytes().iter().enumerate() {
            if *pixel == b'1' {
                canvas.fill_rect(
                    x + col_index as i32 * scale,
                    y + row_index as i32 * scale,
                    scale,
                    scale,
                    color,
                );
            }
        }
    }
}

fn pixel_glyph(ch: char) -> [&'static str; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [
            "01110", "10001", "10001", "11111", "10001", "10001", "10001",
        ],
        'B' => [
            "11110", "10001", "10001", "11110", "10001", "10001", "11110",
        ],
        'C' => [
            "01111", "10000", "10000", "10000", "10000", "10000", "01111",
        ],
        'D' => [
            "11110", "10001", "10001", "10001", "10001", "10001", "11110",
        ],
        'E' => [
            "11111", "10000", "10000", "11110", "10000", "10000", "11111",
        ],
        'F' => [
            "11111", "10000", "10000", "11110", "10000", "10000", "10000",
        ],
        'G' => [
            "01111", "10000", "10000", "10111", "10001", "10001", "01111",
        ],
        'H' => [
            "10001", "10001", "10001", "11111", "10001", "10001", "10001",
        ],
        'I' => [
            "11111", "00100", "00100", "00100", "00100", "00100", "11111",
        ],
        'J' => [
            "00111", "00010", "00010", "00010", "10010", "10010", "01100",
        ],
        'K' => [
            "10001", "10010", "10100", "11000", "10100", "10010", "10001",
        ],
        'L' => [
            "10000", "10000", "10000", "10000", "10000", "10000", "11111",
        ],
        'M' => [
            "10001", "11011", "10101", "10101", "10001", "10001", "10001",
        ],
        'N' => [
            "10001", "11001", "10101", "10011", "10001", "10001", "10001",
        ],
        'O' => [
            "01110", "10001", "10001", "10001", "10001", "10001", "01110",
        ],
        'P' => [
            "11110", "10001", "10001", "11110", "10000", "10000", "10000",
        ],
        'Q' => [
            "01110", "10001", "10001", "10001", "10101", "10010", "01101",
        ],
        'R' => [
            "11110", "10001", "10001", "11110", "10100", "10010", "10001",
        ],
        'S' => [
            "01111", "10000", "10000", "01110", "00001", "00001", "11110",
        ],
        'T' => [
            "11111", "00100", "00100", "00100", "00100", "00100", "00100",
        ],
        'U' => [
            "10001", "10001", "10001", "10001", "10001", "10001", "01110",
        ],
        'V' => [
            "10001", "10001", "10001", "10001", "10001", "01010", "00100",
        ],
        'W' => [
            "10001", "10001", "10001", "10101", "10101", "10101", "01010",
        ],
        'X' => [
            "10001", "10001", "01010", "00100", "01010", "10001", "10001",
        ],
        'Y' => [
            "10001", "10001", "01010", "00100", "00100", "00100", "00100",
        ],
        'Z' => [
            "11111", "00001", "00010", "00100", "01000", "10000", "11111",
        ],
        '0' => [
            "01110", "10001", "10011", "10101", "11001", "10001", "01110",
        ],
        '1' => [
            "00100", "01100", "00100", "00100", "00100", "00100", "01110",
        ],
        '2' => [
            "01110", "10001", "00001", "00010", "00100", "01000", "11111",
        ],
        '3' => [
            "11110", "00001", "00001", "01110", "00001", "00001", "11110",
        ],
        '4' => [
            "00010", "00110", "01010", "10010", "11111", "00010", "00010",
        ],
        '5' => [
            "11111", "10000", "10000", "11110", "00001", "00001", "11110",
        ],
        '6' => [
            "01110", "10000", "10000", "11110", "10001", "10001", "01110",
        ],
        '7' => [
            "11111", "00001", "00010", "00100", "01000", "01000", "01000",
        ],
        '8' => [
            "01110", "10001", "10001", "01110", "10001", "10001", "01110",
        ],
        '9' => [
            "01110", "10001", "10001", "01111", "00001", "00001", "01110",
        ],
        '-' => [
            "00000", "00000", "00000", "11111", "00000", "00000", "00000",
        ],
        '_' => [
            "00000", "00000", "00000", "00000", "00000", "00000", "11111",
        ],
        '.' => [
            "00000", "00000", "00000", "00000", "00000", "01100", "01100",
        ],
        '[' => [
            "01110", "01000", "01000", "01000", "01000", "01000", "01110",
        ],
        ']' => [
            "01110", "00010", "00010", "00010", "00010", "00010", "01110",
        ],
        ' ' => [
            "00000", "00000", "00000", "00000", "00000", "00000", "00000",
        ],
        _ => [
            "11110", "00001", "00010", "00100", "00000", "00100", "00000",
        ],
    }
}

fn draw_scorebar(
    canvas: &mut Canvas,
    skin_assets: &PreparedSkinAssets,
    progress: f64,
    width: u32,
    hud_scale: f64,
) {
    let x = 18.0 * hud_scale;
    let y = 18.0 * hud_scale;
    let hud_width = (width as f64 * 0.24).clamp(220.0 * hud_scale, 420.0 * hud_scale);
    let background_height = (12.0 * hud_scale).round().max(1.0) as i32;
    canvas.fill_rect(
        x as i32,
        y as i32,
        hud_width as i32,
        background_height,
        Color::rgba(0, 0, 0, 125),
    );

    let bar_width = (hud_width * (1.0 - progress * 0.15)).max(80.0 * hud_scale);
    let bar_height = 8.0 * hud_scale;
    if let Some(colour) = skin_assets.scorebar_colour.as_ref() {
        canvas.draw_image_top_left_scaled(colour, x, y, bar_width, 12.0 * hud_scale, 220);
    } else {
        canvas.fill_rect(
            x as i32,
            y as i32,
            bar_width as i32,
            bar_height.round().max(1.0) as i32,
            Color::rgba(115, 255, 125, 220),
        );
    }
}

fn draw_key_overlay(
    canvas: &mut Canvas,
    skin_assets: &PreparedSkinAssets,
    keys: i32,
    width: u32,
    height: u32,
    hud_scale: f64,
) {
    let key_states = [
        keys & 1 != 0 || keys & 4 != 0,
        keys & 2 != 0 || keys & 8 != 0,
    ];
    let start_x = width as f64 - 250.0 * hud_scale;
    let y = height as f64 - 92.0 * hud_scale;
    for (index, pressed) in key_states.iter().enumerate() {
        let x = start_x + index as f64 * 112.0 * hud_scale;
        canvas.fill_rect(
            (x - 48.0 * hud_scale) as i32,
            (y - 28.0 * hud_scale) as i32,
            (96.0 * hud_scale).round().max(1.0) as i32,
            (56.0 * hud_scale).round().max(1.0) as i32,
            Color::rgba(0, 0, 0, 135),
        );
        canvas.stroke_rect(
            (x - 48.0 * hud_scale) as i32,
            (y - 28.0 * hud_scale) as i32,
            (96.0 * hud_scale).round().max(1.0) as i32,
            (56.0 * hud_scale).round().max(1.0) as i32,
            (2.0 * hud_scale).round().max(1.0) as i32,
            if *pressed {
                Color::rgba(255, 230, 125, 210)
            } else {
                Color::rgba(255, 255, 255, 110)
            },
        );
        if let Some(key) = skin_assets.input_overlay_key.as_ref() {
            canvas.draw_centered_image_native(key, x, y, if *pressed { 255 } else { 135 });
        } else {
            canvas.fill_rect(
                (x - 36.0 * hud_scale) as i32,
                (y - 20.0 * hud_scale) as i32,
                (72.0 * hud_scale).round().max(1.0) as i32,
                (40.0 * hud_scale).round().max(1.0) as i32,
                if *pressed {
                    Color::rgba(255, 255, 255, 210)
                } else {
                    Color::rgba(255, 255, 255, 80)
                },
            );
        }
    }
}

fn draw_hit_bursts(
    canvas: &mut Canvas,
    replay_visual_timeline: &ReplayVisualTimeline,
    prepared_hit_objects: &PreparedHitObjects,
    beatmap: &Beatmap,
    skin_assets: &PreparedSkinAssets,
    time_ms: i32,
    mods: i32,
) {
    for judgement in replay_visual_timeline.recent_judgements(time_ms, 800) {
        let lifetime_ms = judgement_visibility_ms(judgement.result);
        let age = time_ms - judgement.time;
        if !(0..=lifetime_ms).contains(&age) {
            continue;
        }
        let alpha = judgement_alpha(judgement.result, age, lifetime_ms);
        if alpha == 0 {
            continue;
        }
        let Some(prepared) = prepared_hit_objects.objects.get(judgement.object_index) else {
            continue;
        };
        let Some(object) = beatmap.hit_objects.get(judgement.object_index) else {
            continue;
        };
        if has_hidden(mods) && matches!(object.kind, HitObjectKind::Slider { .. }) {
            continue;
        }
        let (anchor_x, anchor_y) = judgement_anchor(prepared, object, judgement.result);
        if judgement.result != JudgementResult::Miss {
            draw_hit_lighting(canvas, anchor_x, anchor_y, judgement.result, age);
        }
        let y = judgement_display_y(anchor_y, judgement.result, age);
        if let Some(image) = judgement_image(skin_assets, judgement.result) {
            if image.width() > 2 && image.height() > 2 {
                canvas.draw_centered_image_scaled(
                    image,
                    anchor_x,
                    y,
                    judgement_scale(judgement.result, age, lifetime_ms),
                    alpha,
                );
            }
        }
    }
}

fn draw_hit_lighting(canvas: &mut Canvas, x: f64, y: f64, result: JudgementResult, age_ms: i32) {
    let progress = (f64::from(age_ms) / 360.0).clamp(0.0, 1.0);
    let intensity = 1.0 - progress;
    let color = match result {
        JudgementResult::Hit300 => Color::rgba(255, 235, 150, (92.0 * intensity) as u8),
        JudgementResult::Hit100 => Color::rgba(120, 210, 255, (82.0 * intensity) as u8),
        JudgementResult::Hit50 => Color::rgba(140, 255, 150, (76.0 * intensity) as u8),
        JudgementResult::Miss => return,
    };
    let core = match result {
        JudgementResult::Hit300 => Color::rgba(255, 255, 255, (96.0 * intensity) as u8),
        JudgementResult::Hit100 => Color::rgba(210, 245, 255, (78.0 * intensity) as u8),
        JudgementResult::Hit50 => Color::rgba(210, 255, 210, (68.0 * intensity) as u8),
        JudgementResult::Miss => return,
    };

    canvas.fill_circle(x, y, 18.0 + progress * 34.0, color);
    canvas.stroke_circle(
        x,
        y,
        34.0 + progress * 62.0,
        5.0,
        color.with_alpha((f64::from(color.a) * 0.8) as u8),
    );
    if age_ms < 120 {
        canvas.fill_circle(x, y, 9.0 + progress * 12.0, core);
    }
}

fn judgement_image(
    skin_assets: &PreparedSkinAssets,
    result: JudgementResult,
) -> Option<&RgbaImage> {
    match result {
        JudgementResult::Hit300 => skin_assets.hit300.as_ref(),
        JudgementResult::Hit100 => skin_assets.hit100.as_ref().or(skin_assets.hit300.as_ref()),
        JudgementResult::Hit50 => skin_assets.hit50.as_ref().or(skin_assets.hit300.as_ref()),
        JudgementResult::Miss => skin_assets.hit0.as_ref(),
    }
}

fn judgement_visibility_ms(result: JudgementResult) -> i32 {
    match result {
        JudgementResult::Hit300 => 420,
        JudgementResult::Hit100 => 700,
        JudgementResult::Hit50 => 650,
        JudgementResult::Miss => 760,
    }
}

fn judgement_alpha(result: JudgementResult, age_ms: i32, lifetime_ms: i32) -> u8 {
    let hold_ms = match result {
        JudgementResult::Hit300 => 40,
        JudgementResult::Hit100 => 120,
        JudgementResult::Hit50 => 100,
        JudgementResult::Miss => 140,
    };
    if age_ms <= hold_ms {
        return 255;
    }
    let fade = 1.0 - f64::from(age_ms - hold_ms) / f64::from((lifetime_ms - hold_ms).max(1));
    (fade.clamp(0.0, 1.0) * 255.0) as u8
}

fn judgement_scale(result: JudgementResult, age_ms: i32, lifetime_ms: i32) -> f64 {
    let intro = (f64::from(age_ms) / 90.0).clamp(0.0, 1.0);
    let outro = (f64::from(age_ms) / f64::from(lifetime_ms.max(1))).clamp(0.0, 1.0);
    let base = match result {
        JudgementResult::Hit300 => 1.0,
        JudgementResult::Hit100 => 1.08,
        JudgementResult::Hit50 => 1.05,
        JudgementResult::Miss => 1.14,
    };
    base * (0.94 + intro * 0.06 + outro * 0.02)
}

fn judgement_display_y(anchor_y: f64, result: JudgementResult, age_ms: i32) -> f64 {
    match result {
        JudgementResult::Miss => anchor_y - 6.0 + f64::from(age_ms) * 0.01,
        _ => anchor_y - f64::from(age_ms) * 0.018,
    }
}

fn judgement_anchor(
    prepared_object: &PreparedHitObject,
    object: &HitObject,
    result: JudgementResult,
) -> (f64, f64) {
    if matches!(object.kind, HitObjectKind::Slider { .. }) && result != JudgementResult::Miss {
        return prepared_object
            .slider_screen_points
            .last()
            .copied()
            .unwrap_or((prepared_object.screen_x, prepared_object.screen_y));
    }

    (prepared_object.screen_x, prepared_object.screen_y)
}

fn draw_prepared_cursor_trail(canvas: &mut Canvas, points: &[PreparedCursorTrailPoint]) {
    for point in points {
        canvas.fill_circle(point.x, point.y, point.radius, point.color);
    }
}

fn should_draw_cursor_trail_sample(beatmap: &Beatmap, sample_time_ms: i32, mods: i32) -> bool {
    let _ = (beatmap, sample_time_ms, mods);
    true
}

fn should_draw_cursor_trail(beatmap: &Beatmap, time_ms: i32, mods: i32) -> bool {
    let _ = (beatmap, time_ms, mods);
    true
}

fn cursor_trail_points(
    beatmap: &Beatmap,
    replay_frames: &[ReplayFrame],
    mods: i32,
    time_ms: i32,
) -> Vec<SampledCursor> {
    if !should_draw_cursor_trail(beatmap, time_ms, mods) {
        return Vec::new();
    }

    let start_time = (time_ms - CURSOR_TRAIL_MS).max(0);
    let mut points = Vec::new();
    let mut sample_time = start_time;
    while sample_time <= time_ms {
        if should_draw_cursor_trail_sample(beatmap, sample_time, mods)
            && let Some(point) = sample_cursor_for_mods(beatmap, replay_frames, sample_time, mods)
        {
            points.push(point);
        }
        sample_time += 20;
    }
    points
}

fn cursor_trail_count(
    beatmap: &Beatmap,
    replay_frames: &[ReplayFrame],
    mods: i32,
    time_ms: i32,
) -> usize {
    cursor_trail_points(beatmap, replay_frames, mods, time_ms).len()
}

#[derive(Debug)]
struct ActiveObjectTimeline {
    active_indices: Vec<usize>,
    next_index: usize,
    preempt_ms: i32,
}

impl ActiveObjectTimeline {
    fn new(hit_objects: &[HitObject], preempt_ms: i32) -> Self {
        let _ = hit_objects;
        Self {
            active_indices: Vec::new(),
            next_index: 0,
            preempt_ms,
        }
    }

    fn update<'a>(&'a mut self, hit_objects: &[HitObject], time_ms: i32) -> &'a [usize] {
        let visible_end = time_ms + self.preempt_ms;

        while self.next_index < hit_objects.len()
            && hit_objects[self.next_index].time <= visible_end
        {
            self.active_indices.push(self.next_index);
            self.next_index += 1;
        }

        self.active_indices.retain(|&index| {
            let object = &hit_objects[index];
            object_visible_end(object) >= time_ms
        });

        &self.active_indices
    }
}

fn active_indices_for_time(hit_objects: &[HitObject], time_ms: i32, preempt_ms: i32) -> Vec<usize> {
    let visible_end = time_ms + preempt_ms;
    let mut indices = Vec::new();
    for (index, object) in hit_objects.iter().enumerate() {
        if object.time > visible_end {
            break;
        }
        if object_visible_end(object) >= time_ms {
            indices.push(index);
        }
    }
    indices
}

fn approach_preempt_ms(approach_rate: f64) -> i32 {
    let ar = approach_rate.clamp(0.0, 10.0);
    if ar < 5.0 {
        (1800.0 - 120.0 * ar).round() as i32
    } else {
        (1200.0 - 150.0 * (ar - 5.0)).round() as i32
    }
}

fn approach_fade_in_ms(approach_rate: f64, preempt_ms: i32) -> i32 {
    let ar = approach_rate.clamp(0.0, 10.0);
    let fade = if ar < 5.0 {
        1200.0 + 600.0 * (5.0 - ar) / 5.0
    } else {
        1200.0 - 750.0 * (ar - 5.0) / 5.0
    };
    (fade.round() as i32).clamp(120, preempt_ms.max(120))
}

fn target_sequence_frame_count(duration_ms: u32, fps: u32) -> u32 {
    if duration_ms == 0 || fps == 0 {
        return 0;
    }
    ((u64::from(duration_ms) * u64::from(fps)).div_ceil(1000)) as u32
}

fn frame_time_ms(frame_index: u32, fps: u32) -> i32 {
    if fps == 0 {
        return 0;
    }
    ((u64::from(frame_index) * 1000) / u64::from(fps)) as i32
}

fn hud_scale(width: u32, height: u32) -> f64 {
    (f64::from(width) / 1920.0)
        .min(f64::from(height) / 1080.0)
        .max(0.1)
}

fn scaled_width(base_width: f64, scale: f64) -> u32 {
    (base_width * scale).round().max(1.0) as u32
}

fn average_count(total: usize, frame_count: u32) -> f64 {
    if frame_count == 0 {
        0.0
    } else {
        total as f64 / frame_count as f64
    }
}

fn resolve_background_path(beatmap_dir: &Path, beatmap: &Beatmap) -> Option<PathBuf> {
    let filename = beatmap.background_filename.as_deref()?;
    let path = Path::new(filename);
    if path.is_absolute()
        || path.components().any(|component| {
            matches!(
                component,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        })
    {
        return None;
    }
    Some(beatmap_dir.join(path))
}

fn load_background(path: &Path) -> Result<DynamicImage, String> {
    ImageReader::open(path)
        .map_err(|error| format!("open background {}: {error}", path.display()))?
        .decode()
        .map_err(|error| format!("decode background {}: {error}", path.display()))
}

#[derive(Debug)]
struct SkinAssets {
    cursor: Option<RgbaImage>,
    cursor_trail: Option<RgbaImage>,
    hitcircle: Option<RgbaImage>,
    hitcircle_overlay: Option<RgbaImage>,
    approach_circle: Option<RgbaImage>,
    slider_ball: Option<RgbaImage>,
    slider_follow_circle: Option<RgbaImage>,
    slider_score_point: Option<RgbaImage>,
    reverse_arrow: Option<RgbaImage>,
    follow_point: Option<RgbaImage>,
    mod_icons: Vec<ModIconAsset>,
    slider_border: ComboColor,
    slider_track_override: Option<ComboColor>,
    default_digits: Vec<Option<RgbaImage>>,
    score_digits: Vec<Option<RgbaImage>>,
    score_x: Option<RgbaImage>,
    score_percent: Option<RgbaImage>,
    score_dot: Option<RgbaImage>,
    scorebar_colour: Option<RgbaImage>,
    input_overlay_key: Option<RgbaImage>,
    hit300: Option<RgbaImage>,
    hit100: Option<RgbaImage>,
    hit50: Option<RgbaImage>,
    hit0: Option<RgbaImage>,
}

impl Default for SkinAssets {
    fn default() -> Self {
        Self {
            cursor: None,
            cursor_trail: None,
            hitcircle: None,
            hitcircle_overlay: None,
            approach_circle: None,
            slider_ball: None,
            slider_follow_circle: None,
            slider_score_point: None,
            reverse_arrow: None,
            follow_point: None,
            mod_icons: Vec::new(),
            slider_border: ComboColor {
                r: 255,
                g: 255,
                b: 255,
            },
            slider_track_override: None,
            default_digits: Vec::new(),
            score_digits: Vec::new(),
            score_x: None,
            score_percent: None,
            score_dot: None,
            scorebar_colour: None,
            input_overlay_key: None,
            hit300: None,
            hit100: None,
            hit50: None,
            hit0: None,
        }
    }
}

impl SkinAssets {
    fn loaded_count(&self) -> usize {
        [
            self.cursor.as_ref(),
            self.cursor_trail.as_ref(),
            self.hitcircle.as_ref(),
            self.hitcircle_overlay.as_ref(),
            self.approach_circle.as_ref(),
            self.slider_ball.as_ref(),
            self.slider_follow_circle.as_ref(),
            self.slider_score_point.as_ref(),
            self.reverse_arrow.as_ref(),
            self.follow_point.as_ref(),
            self.score_x.as_ref(),
            self.score_percent.as_ref(),
            self.score_dot.as_ref(),
            self.scorebar_colour.as_ref(),
            self.input_overlay_key.as_ref(),
            self.hit300.as_ref(),
            self.hit100.as_ref(),
            self.hit50.as_ref(),
            self.hit0.as_ref(),
        ]
        .into_iter()
        .flatten()
        .count()
            + self
                .default_digits
                .iter()
                .filter(|digit| digit.is_some())
                .count()
            + self
                .score_digits
                .iter()
                .filter(|digit| digit.is_some())
                .count()
    }
}

fn load_skin_assets(skin_dir: &Path) -> SkinAssets {
    let skin_ini = parse_skin_ini(skin_dir);
    SkinAssets {
        cursor: load_first_skin_image(skin_dir, &["cursor@2x.png", "cursor.png"]),
        cursor_trail: load_first_skin_image(skin_dir, &["cursortrail@2x.png", "cursortrail.png"]),
        hitcircle: load_first_skin_image(skin_dir, &["hitcircle@2x.png", "hitcircle.png"]),
        hitcircle_overlay: load_first_skin_image(
            skin_dir,
            &["hitcircleoverlay@2x.png", "hitcircleoverlay.png"],
        ),
        approach_circle: load_first_skin_image(
            skin_dir,
            &["approachcircle@2x.png", "approachcircle.png"],
        ),
        slider_ball: load_first_skin_image(skin_dir, &["sliderb@2x.png", "sliderb.png"]),
        slider_follow_circle: load_first_skin_image(
            skin_dir,
            &["sliderfollowcircle@2x.png", "sliderfollowcircle.png"],
        ),
        slider_score_point: load_first_skin_image(
            skin_dir,
            &["sliderscorepoint@2x.png", "sliderscorepoint.png"],
        ),
        reverse_arrow: load_first_skin_image(
            skin_dir,
            &["reversearrow@2x.png", "reversearrow.png"],
        ),
        follow_point: load_first_skin_image(skin_dir, &["followpoint@2x.png", "followpoint.png"]),
        mod_icons: load_mod_icons(skin_dir),
        slider_border: skin_ini.slider_border.unwrap_or(ComboColor {
            r: 255,
            g: 255,
            b: 255,
        }),
        slider_track_override: skin_ini.slider_track_override,
        default_digits: load_default_digits(skin_dir),
        score_digits: load_score_digits(skin_dir),
        score_x: load_first_skin_image(skin_dir, &["score-x@2x.png", "score-x.png"]),
        score_percent: load_first_skin_image(
            skin_dir,
            &["score-percent@2x.png", "score-percent.png"],
        ),
        score_dot: load_first_skin_image(skin_dir, &["score-dot@2x.png", "score-dot.png"]),
        scorebar_colour: load_first_skin_image(
            skin_dir,
            &["scorebar-colour@2x.png", "scorebar-colour.png"],
        ),
        input_overlay_key: load_first_skin_image(
            skin_dir,
            &["inputoverlay-key@2x.png", "inputoverlay-key.png"],
        ),
        hit300: load_first_skin_image(
            skin_dir,
            &[
                "hit300-0@2x.png",
                "hit300-0.png",
                "hit300@2x.png",
                "hit300.png",
            ],
        ),
        hit100: load_first_skin_image(
            skin_dir,
            &[
                "hit100-0@2x.png",
                "hit100-0.png",
                "hit100@2x.png",
                "hit100.png",
            ],
        ),
        hit50: load_first_skin_image(
            skin_dir,
            &["hit50-0@2x.png", "hit50-0.png", "hit50@2x.png", "hit50.png"],
        ),
        hit0: load_first_skin_image(
            skin_dir,
            &["hit0-0@2x.png", "hit0-0.png", "hit0@2x.png", "hit0.png"],
        ),
    }
}

fn load_default_digits(skin_dir: &Path) -> Vec<Option<RgbaImage>> {
    (0..=9)
        .map(|digit| {
            load_first_skin_image(
                skin_dir,
                &[
                    &format!("default-{digit}@2x.png"),
                    &format!("default-{digit}.png"),
                ],
            )
        })
        .collect()
}

fn load_score_digits(skin_dir: &Path) -> Vec<Option<RgbaImage>> {
    (0..=9)
        .map(|digit| {
            load_first_skin_image(
                skin_dir,
                &[
                    &format!("score-{digit}@2x.png"),
                    &format!("score-{digit}.png"),
                ],
            )
        })
        .collect()
}

fn load_first_skin_image(skin_dir: &Path, filenames: &[&str]) -> Option<RgbaImage> {
    filenames.iter().find_map(|filename| {
        ImageReader::open(skin_dir.join(filename))
            .ok()?
            .decode()
            .ok()
            .map(|image| image.to_rgba8())
    })
}

#[derive(Debug, Clone)]
struct ModIconAsset {
    bit: i32,
    acronym: &'static str,
    color: Color,
}

#[derive(Debug, Default)]
struct SkinIni {
    slider_border: Option<ComboColor>,
    slider_track_override: Option<ComboColor>,
}

fn parse_skin_ini(skin_dir: &Path) -> SkinIni {
    let Some(path) = find_skin_ini(skin_dir) else {
        return SkinIni::default();
    };
    let Ok(content) = fs::read_to_string(path) else {
        return SkinIni::default();
    };
    let mut ini = SkinIni::default();
    for raw_line in content.lines() {
        let line = raw_line.trim();
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        match key.trim() {
            "SliderBorder" => ini.slider_border = parse_skin_color(value),
            "SliderTrackOverride" => ini.slider_track_override = parse_skin_color(value),
            _ => {}
        }
    }
    ini
}

fn find_skin_ini(skin_dir: &Path) -> Option<PathBuf> {
    ["skin.ini", "Skin.ini"]
        .into_iter()
        .map(|filename| skin_dir.join(filename))
        .find(|path| path.is_file())
}

fn parse_skin_color(value: &str) -> Option<ComboColor> {
    let mut parts = value.split(',').map(str::trim);
    Some(ComboColor {
        r: parts.next()?.parse().ok()?,
        g: parts.next()?.parse().ok()?,
        b: parts.next()?.parse().ok()?,
    })
}

fn load_mod_icons(_skin_dir: &Path) -> Vec<ModIconAsset> {
    mod_icon_specs()
        .into_iter()
        .map(|spec| ModIconAsset {
            bit: spec.bit,
            acronym: spec.acronym,
            color: spec.color,
        })
        .collect()
}

#[derive(Debug, Clone, Copy)]
struct ModIconSpec {
    bit: i32,
    acronym: &'static str,
    color: Color,
}

fn mod_icon_specs() -> Vec<ModIconSpec> {
    vec![
        ModIconSpec {
            bit: MOD_NO_FAIL,
            acronym: "NF",
            color: Color::rgb(65, 185, 90),
        },
        ModIconSpec {
            bit: MOD_EASY,
            acronym: "EZ",
            color: Color::rgb(73, 192, 108),
        },
        ModIconSpec {
            bit: MOD_TOUCH_DEVICE,
            acronym: "TD",
            color: Color::rgb(82, 164, 214),
        },
        ModIconSpec {
            bit: MOD_HIDDEN,
            acronym: "HD",
            color: Color::rgb(247, 188, 57),
        },
        ModIconSpec {
            bit: MOD_HARD_ROCK,
            acronym: "HR",
            color: Color::rgb(233, 74, 74),
        },
        ModIconSpec {
            bit: MOD_SUDDEN_DEATH,
            acronym: "SD",
            color: Color::rgb(217, 72, 84),
        },
        ModIconSpec {
            bit: MOD_DOUBLE_TIME,
            acronym: "DT",
            color: Color::rgb(80, 161, 238),
        },
        ModIconSpec {
            bit: MOD_RELAX,
            acronym: "RX",
            color: Color::rgb(94, 188, 232),
        },
        ModIconSpec {
            bit: MOD_HALF_TIME,
            acronym: "HT",
            color: Color::rgb(128, 148, 174),
        },
        ModIconSpec {
            bit: MOD_NIGHTCORE,
            acronym: "NC",
            color: Color::rgb(174, 95, 230),
        },
        ModIconSpec {
            bit: MOD_FLASHLIGHT,
            acronym: "FL",
            color: Color::rgb(112, 90, 210),
        },
        ModIconSpec {
            bit: MOD_AUTOPLAY,
            acronym: "AT",
            color: Color::rgb(86, 190, 190),
        },
        ModIconSpec {
            bit: MOD_SPUN_OUT,
            acronym: "SO",
            color: Color::rgb(230, 156, 66),
        },
        ModIconSpec {
            bit: MOD_AUTOPILOT,
            acronym: "AP",
            color: Color::rgb(121, 164, 238),
        },
        ModIconSpec {
            bit: MOD_PERFECT,
            acronym: "PF",
            color: Color::rgb(220, 82, 118),
        },
        ModIconSpec {
            bit: MOD_SCORE_V2,
            acronym: "V2",
            color: Color::rgb(88, 180, 210),
        },
    ]
}

#[derive(Debug)]
struct PreparedSkinAssets {
    cursor: Option<RgbaImage>,
    cursor_trail: Option<RgbaImage>,
    hitcircle: Option<RgbaImage>,
    hitcircle_overlay: Option<RgbaImage>,
    approach_circle: Option<RgbaImage>,
    slider_ball: Option<RgbaImage>,
    slider_follow_circle: Option<RgbaImage>,
    slider_score_point: Option<RgbaImage>,
    reverse_arrow: Option<RgbaImage>,
    follow_point: Option<RgbaImage>,
    mod_icons: Vec<ModIconAsset>,
    slider_border: ComboColor,
    slider_track_override: Option<ComboColor>,
    default_digits: Vec<Option<RgbaImage>>,
    score_digits: Vec<Option<RgbaImage>>,
    score_x: Option<RgbaImage>,
    score_percent: Option<RgbaImage>,
    score_dot: Option<RgbaImage>,
    scorebar_colour: Option<RgbaImage>,
    input_overlay_key: Option<RgbaImage>,
    hit300: Option<RgbaImage>,
    hit100: Option<RgbaImage>,
    hit50: Option<RgbaImage>,
    hit0: Option<RgbaImage>,
}

impl Default for PreparedSkinAssets {
    fn default() -> Self {
        Self {
            cursor: None,
            cursor_trail: None,
            hitcircle: None,
            hitcircle_overlay: None,
            approach_circle: None,
            slider_ball: None,
            slider_follow_circle: None,
            slider_score_point: None,
            reverse_arrow: None,
            follow_point: None,
            mod_icons: Vec::new(),
            slider_border: ComboColor {
                r: 255,
                g: 255,
                b: 255,
            },
            slider_track_override: None,
            default_digits: Vec::new(),
            score_digits: Vec::new(),
            score_x: None,
            score_percent: None,
            score_dot: None,
            scorebar_colour: None,
            input_overlay_key: None,
            hit300: None,
            hit100: None,
            hit50: None,
            hit0: None,
        }
    }
}

impl PreparedSkinAssets {
    fn new(
        skin_assets: &SkinAssets,
        transform: PlayfieldTransform,
        circle_size: f64,
        width: u32,
        height: u32,
    ) -> Self {
        let radius = osu_circle_radius(circle_size) * transform.scale;
        let hitcircle_width = (radius * 2.0).ceil().max(1.0) as u32;
        let hud_scale = hud_scale(width, height);
        Self {
            cursor: skin_assets
                .cursor
                .as_ref()
                .map(|image| scale_image(image, (radius * 1.18).ceil().max(1.0) as u32)),
            cursor_trail: skin_assets
                .cursor_trail
                .as_ref()
                .map(|image| scale_image(image, (radius * 0.5).ceil().max(1.0) as u32)),
            hitcircle: skin_assets
                .hitcircle
                .as_ref()
                .map(|image| scale_image(image, hitcircle_width)),
            hitcircle_overlay: skin_assets
                .hitcircle_overlay
                .as_ref()
                .map(|image| scale_image(image, hitcircle_width)),
            approach_circle: skin_assets
                .approach_circle
                .as_ref()
                .map(|image| scale_image(image, (radius * 6.4).ceil().max(1.0) as u32)),
            slider_ball: skin_assets
                .slider_ball
                .as_ref()
                .map(|image| scale_image(image, hitcircle_width)),
            slider_follow_circle: skin_assets
                .slider_follow_circle
                .as_ref()
                .map(|image| scale_image(image, (radius * 3.1).ceil().max(1.0) as u32)),
            slider_score_point: skin_assets
                .slider_score_point
                .as_ref()
                .map(|image| scale_image(image, (radius * 0.38).ceil().max(1.0) as u32)),
            reverse_arrow: skin_assets
                .reverse_arrow
                .as_ref()
                .map(|image| scale_image(image, (radius * 1.45).ceil().max(1.0) as u32)),
            follow_point: skin_assets
                .follow_point
                .as_ref()
                .filter(|image| image.width() > 2 && image.height() > 2)
                .map(|image| scale_image(image, (radius * 0.45).ceil().max(1.0) as u32)),
            mod_icons: skin_assets.mod_icons.clone(),
            slider_border: skin_assets.slider_border,
            slider_track_override: skin_assets.slider_track_override,
            default_digits: skin_assets
                .default_digits
                .iter()
                .map(|digit| {
                    digit
                        .as_ref()
                        .map(|image| scale_image(image, (radius * 0.7).ceil().max(1.0) as u32))
                })
                .collect(),
            score_digits: skin_assets
                .score_digits
                .iter()
                .map(|digit| {
                    digit
                        .as_ref()
                        .map(|image| scale_image(image, scaled_width(28.0, hud_scale)))
                })
                .collect(),
            score_x: skin_assets
                .score_x
                .as_ref()
                .map(|image| scale_image(image, scaled_width(30.0, hud_scale))),
            score_percent: skin_assets
                .score_percent
                .as_ref()
                .map(|image| scale_image(image, scaled_width(30.0, hud_scale))),
            score_dot: skin_assets
                .score_dot
                .as_ref()
                .map(|image| scale_image(image, scaled_width(14.0, hud_scale))),
            scorebar_colour: skin_assets.scorebar_colour.clone(),
            input_overlay_key: skin_assets
                .input_overlay_key
                .as_ref()
                .map(|image| scale_image(image, scaled_width(92.0, hud_scale))),
            hit300: skin_assets
                .hit300
                .as_ref()
                .map(|image| scale_image(image, (radius * 1.5).ceil().max(1.0) as u32)),
            hit100: skin_assets
                .hit100
                .as_ref()
                .map(|image| scale_image(image, (radius * 1.5).ceil().max(1.0) as u32)),
            hit50: skin_assets
                .hit50
                .as_ref()
                .map(|image| scale_image(image, (radius * 1.5).ceil().max(1.0) as u32)),
            hit0: skin_assets
                .hit0
                .as_ref()
                .map(|image| scale_image(image, (radius * 1.5).ceil().max(1.0) as u32)),
        }
    }
}

#[derive(Debug, Default)]
struct PreparedHitObjects {
    objects: Vec<PreparedHitObject>,
}

#[derive(Debug, Default)]
struct PreparedHitObject {
    screen_x: f64,
    screen_y: f64,
    slider_screen_points: Vec<(f64, f64)>,
    slider_body_pixels: Vec<PreparedSliderPixel>,
}

#[derive(Debug, Clone, Copy)]
struct PreparedSliderPixel {
    index: usize,
    distance: f32,
}

impl PreparedHitObjects {
    fn new(
        beatmap: &Beatmap,
        transform: PlayfieldTransform,
        width: u32,
        height: u32,
        prepare_slider_pixels: bool,
    ) -> Self {
        let slider_radius = osu_circle_radius(beatmap.circle_size) * transform.scale;
        let objects = beatmap
            .hit_objects
            .iter()
            .map(|object| {
                PreparedHitObject::new(
                    object,
                    transform,
                    width,
                    height,
                    slider_radius,
                    prepare_slider_pixels,
                )
            })
            .collect();
        Self { objects }
    }
}

impl PreparedHitObject {
    fn new(
        object: &HitObject,
        transform: PlayfieldTransform,
        width: u32,
        height: u32,
        slider_radius: f64,
        prepare_slider_pixels: bool,
    ) -> Self {
        let (screen_x, screen_y) = transform.map(object.stacked_x, object.stacked_y);
        let slider_screen_points = match object.kind {
            HitObjectKind::Slider { ref curve, .. } => slider_points(object, curve)
                .into_iter()
                .map(|(x, y)| transform.map(x, y))
                .collect(),
            _ => Vec::new(),
        };
        let slider_body_pixels = if prepare_slider_pixels && slider_screen_points.len() >= 2 {
            collect_slider_body_pixels(width, height, &slider_screen_points, slider_radius)
        } else {
            Vec::new()
        };
        Self {
            screen_x,
            screen_y,
            slider_screen_points,
            slider_body_pixels,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct PreparedCursorTrailPoint {
    x: f64,
    y: f64,
    radius: f64,
    color: Color,
}

fn scale_image(image: &RgbaImage, target_width: u32) -> RgbaImage {
    let source_width = image.width();
    let source_height = image.height();
    if source_width == 0 || source_height == 0 || target_width == 0 {
        return RgbaImage::new(0, 0);
    }

    let scale = f64::from(target_width) / f64::from(source_width);
    let target_height = (f64::from(source_height) * scale).ceil().max(1.0) as u32;
    let mut output = RgbaImage::new(target_width, target_height);
    for y in 0..target_height {
        let source_y = (f64::from(y) / scale)
            .floor()
            .clamp(0.0, f64::from(source_height - 1)) as u32;
        for x in 0..target_width {
            let source_x = (f64::from(x) / scale)
                .floor()
                .clamp(0.0, f64::from(source_width - 1)) as u32;
            output.put_pixel(x, y, *image.get_pixel(source_x, source_y));
        }
    }
    output
}

fn collect_slider_body_pixels(
    width: u32,
    height: u32,
    points: &[(f64, f64)],
    outer_radius: f64,
) -> Vec<PreparedSliderPixel> {
    if width == 0 || height == 0 || points.len() < 2 {
        return Vec::new();
    }

    let pixel_count = (width as usize).saturating_mul(height as usize);
    let mut distances = vec![f32::INFINITY; pixel_count];
    for pair in points.windows(2) {
        collect_slider_segment_pixels(
            &mut distances,
            width,
            height,
            pair[0],
            pair[1],
            outer_radius,
        );
    }

    distances
        .into_iter()
        .enumerate()
        .filter_map(|(pixel_index, distance)| {
            distance.is_finite().then_some(PreparedSliderPixel {
                index: pixel_index * 3,
                distance,
            })
        })
        .collect()
}

fn collect_slider_segment_pixels(
    distances: &mut [f32],
    width: u32,
    height: u32,
    start: (f64, f64),
    end: (f64, f64),
    outer_radius: f64,
) {
    let radius = outer_radius.max(0.5);
    let min_x = ((start.0.min(end.0) - radius).floor() as i32).max(0);
    let max_x = ((start.0.max(end.0) + radius).ceil() as i32).min(width as i32 - 1);
    let min_y = ((start.1.min(end.1) - radius).floor() as i32).max(0);
    let max_y = ((start.1.max(end.1) + radius).ceil() as i32).min(height as i32 - 1);
    if min_x > max_x || min_y > max_y {
        return;
    }

    let radius_sq = radius * radius;
    for y in min_y..=max_y {
        let mut pixel_index = y as usize * width as usize + min_x as usize;
        for x in min_x..=max_x {
            let point = (x as f64 + 0.5, y as f64 + 0.5);
            let distance_sq_to_segment = distance_squared_to_segment(point, start, end);
            if distance_sq_to_segment <= radius_sq {
                let distance = distance_sq_to_segment.sqrt() as f32;
                if distance < distances[pixel_index] {
                    distances[pixel_index] = distance;
                }
            }
            pixel_index += 1;
        }
    }
}

fn draw_background_placeholder(canvas: &mut Canvas) {
    let height = canvas.height.max(1);
    for y in 0..height {
        let t = y as f64 / height as f64;
        let color = Color::rgb(
            (20.0 + 14.0 * t) as u8,
            (24.0 + 18.0 * t) as u8,
            (30.0 + 24.0 * t) as u8,
        );
        canvas.draw_hline(0, canvas.width as i32 - 1, y as i32, color);
    }
}

fn draw_playfield(canvas: &mut Canvas, transform: PlayfieldTransform) {
    let left = transform.offset_x.round() as i32;
    let top = transform.offset_y.round() as i32;
    let right = (transform.offset_x + OSU_PLAYFIELD_WIDTH * transform.scale).round() as i32;
    let bottom = (transform.offset_y + OSU_PLAYFIELD_HEIGHT * transform.scale).round() as i32;
    canvas.fill_rect(
        left,
        top,
        right - left,
        bottom - top,
        Color::rgba(0, 0, 0, 55),
    );
    canvas.stroke_rect(
        left,
        top,
        right - left,
        bottom - top,
        2,
        Color::rgba(255, 255, 255, 55),
    );
}

fn draw_hit_object(
    canvas: &mut Canvas,
    transform: PlayfieldTransform,
    skin_assets: &PreparedSkinAssets,
    beatmap: &Beatmap,
    mods: i32,
    object: &HitObject,
    prepared_object: &PreparedHitObject,
    time_ms: i32,
) -> HitObjectDrawResult {
    if !should_draw_hit_object(object, time_ms, mods) {
        return HitObjectDrawResult::hidden();
    }

    let preempt_ms = approach_preempt_ms(beatmap.approach_rate);
    let fade_in_ms = approach_fade_in_ms(beatmap.approach_rate, preempt_ms);
    let visible_start = object.time - preempt_ms;
    let visible_end = object_visible_end(object);
    if time_ms < visible_start || time_ms > visible_end {
        return HitObjectDrawResult::hidden();
    }

    let (x, y) = (prepared_object.screen_x, prepared_object.screen_y);
    let radius = osu_circle_radius(beatmap.circle_size) * transform.scale;
    let approach_progress = approach_progress(object.time, time_ms, preempt_ms);
    let alpha = object_alpha(object, time_ms, preempt_ms, fade_in_ms, mods);
    if alpha == 0 {
        return HitObjectDrawResult::hidden();
    }
    let combo_color = combo_color_for_object(beatmap, object, alpha);
    let mut slider_body_visible = false;

    match object.kind {
        HitObjectKind::Circle => {
            draw_circle_with_skin(canvas, skin_assets, x, y, radius, alpha, combo_color);
            draw_combo_number(
                canvas,
                skin_assets,
                x,
                y,
                radius,
                object.combo_number,
                alpha,
            );
            if time_ms < object.time && !has_hidden(mods) {
                draw_approach_circle(
                    canvas,
                    skin_assets,
                    x,
                    y,
                    radius * approach_circle_scale(approach_progress),
                    alpha,
                );
            }
        }
        HitObjectKind::Slider { repeat_count, .. } => {
            let slider_alpha = slider_object_alpha(object, time_ms, alpha, mods);
            if has_hidden(mods) && slider_alpha == 0 {
                return HitObjectDrawResult::hidden();
            }
            let slider_head_alpha = slider_head_alpha(object, time_ms, slider_alpha);
            let slider_head_color = combo_color.with_alpha(slider_head_alpha);
            let (slider_head_x, slider_head_y) =
                slider_head_draw_position(prepared_object, object, x, y, time_ms);
            let slider_head_combo_alpha =
                slider_head_combo_alpha(object, time_ms, slider_head_alpha);
            let slider_body_progress =
                slider_body_progress(object, prepared_object, time_ms, preempt_ms, fade_in_ms);
            if slider_alpha > 0 {
                slider_body_visible = draw_slider_body(
                    canvas,
                    skin_assets,
                    prepared_object,
                    radius,
                    slider_alpha,
                    combo_color.with_alpha(slider_alpha),
                    slider_body_progress,
                );
            }
            let tail_visible = if slider_body_progress.reverse {
                slider_body_progress.end >= 0.995
            } else {
                slider_body_progress.end >= 0.995 && slider_body_progress.start < 0.995
            };
            if tail_visible {
                if repeat_count > 1 {
                    draw_reverse_arrow(
                        canvas,
                        skin_assets,
                        prepared_object,
                        SliderReverseEnd::Tail,
                        (slider_alpha as f64 * 0.86) as u8,
                    );
                }
                if repeat_count > 2 {
                    draw_reverse_arrow(
                        canvas,
                        skin_assets,
                        prepared_object,
                        SliderReverseEnd::Head,
                        (slider_alpha as f64 * 0.72) as u8,
                    );
                }
            }
            if time_ms <= object.time {
                draw_circle_with_skin(
                    canvas,
                    skin_assets,
                    slider_head_x,
                    slider_head_y,
                    radius,
                    slider_head_alpha,
                    slider_head_color,
                );
                draw_combo_number(
                    canvas,
                    skin_assets,
                    slider_head_x,
                    slider_head_y,
                    radius,
                    object.combo_number,
                    slider_head_combo_alpha,
                );
            }
            draw_slider_ball(
                canvas,
                skin_assets,
                prepared_object,
                object,
                time_ms,
                radius,
                slider_alpha,
            );
            if time_ms > object.time {
                draw_circle_with_skin(
                    canvas,
                    skin_assets,
                    slider_head_x,
                    slider_head_y,
                    radius,
                    slider_head_alpha,
                    slider_head_color,
                );
                draw_combo_number(
                    canvas,
                    skin_assets,
                    slider_head_x,
                    slider_head_y,
                    radius,
                    object.combo_number,
                    slider_head_combo_alpha,
                );
            }
            if !has_hidden(mods) {
                draw_slider_follow_circle(
                    canvas,
                    skin_assets,
                    prepared_object,
                    object,
                    time_ms,
                    radius,
                );
            }
            draw_slider_score_points(
                canvas,
                skin_assets,
                prepared_object,
                object,
                time_ms,
                slider_alpha,
                slider_body_progress.end,
            );
            if time_ms < object.time && !has_hidden(mods) {
                draw_approach_circle(
                    canvas,
                    skin_assets,
                    x,
                    y,
                    radius * approach_circle_scale(approach_progress),
                    alpha,
                );
            }
        }
        HitObjectKind::Spinner | HitObjectKind::Hold => {
            canvas.stroke_circle(x, y, radius * 1.6, 5.0, Color::rgba(245, 210, 85, alpha));
        }
        HitObjectKind::Unknown => {
            canvas.stroke_circle(x, y, radius, 3.0, Color::rgba(190, 190, 190, alpha));
        }
    }

    HitObjectDrawResult {
        visible: true,
        slider_body_visible,
    }
}

fn object_visible_end(object: &HitObject) -> i32 {
    match object.kind {
        HitObjectKind::Circle => object.time + HIT_OBJECT_FADE_OUT_MS,
        HitObjectKind::Slider { .. } => object.end_time + SLIDER_FADE_OUT_MS,
        HitObjectKind::Spinner | HitObjectKind::Hold | HitObjectKind::Unknown => {
            object.end_time + SPINNER_FADE_OUT_MS
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct HitObjectDrawResult {
    visible: bool,
    slider_body_visible: bool,
}

impl HitObjectDrawResult {
    fn hidden() -> Self {
        Self {
            visible: false,
            slider_body_visible: false,
        }
    }
}

fn object_alpha(
    object: &HitObject,
    time_ms: i32,
    preempt_ms: i32,
    fade_in_ms: i32,
    mods: i32,
) -> u8 {
    if time_ms < object.time {
        let age = time_ms - (object.time - preempt_ms);
        let fade_in = fade_in_alpha(age, fade_in_ms);
        if has_hidden(mods) {
            return (hidden_pre_hit_alpha(age, preempt_ms) * 255.0) as u8;
        }
        return (fade_in * 255.0) as u8;
    }
    if has_hidden(mods) {
        return 0;
    }
    let fade_ms = match object.kind {
        HitObjectKind::Circle => HIT_OBJECT_FADE_OUT_MS,
        HitObjectKind::Slider { .. } => SLIDER_FADE_OUT_MS,
        HitObjectKind::Spinner | HitObjectKind::Hold | HitObjectKind::Unknown => {
            SPINNER_FADE_OUT_MS
        }
    };
    let fade = 1.0 - f64::from(time_ms - object.end_time) / f64::from(fade_ms);
    (fade.clamp(0.0, 1.0) * 255.0) as u8
}

fn fade_in_alpha(age_ms: i32, fade_in_ms: i32) -> f64 {
    smoothstep(0.0, f64::from(fade_in_ms.max(1)), f64::from(age_ms))
}

fn hidden_pre_hit_alpha(age_ms: i32, preempt_ms: i32) -> f64 {
    let progress = f64::from(age_ms) / f64::from(preempt_ms.max(1));
    let fade_in_end = 0.16;
    let fade_out_start = 0.22;
    let fade_out_end = 0.58;
    if progress < fade_out_start {
        return smoothstep(0.0, fade_in_end, progress);
    }
    if progress < fade_out_end {
        return 1.0 - smoothstep(fade_out_start, fade_out_end, progress);
    }
    0.0
}

fn should_draw_hit_object(object: &HitObject, time_ms: i32, mods: i32) -> bool {
    !hidden_slider_has_disappeared(object, time_ms, mods)
}

fn slider_object_alpha(object: &HitObject, time_ms: i32, base_alpha: u8, mods: i32) -> u8 {
    if !matches!(object.kind, HitObjectKind::Slider { .. }) {
        return base_alpha;
    }
    if hidden_slider_has_disappeared(object, time_ms, mods) {
        return 0;
    }
    base_alpha
}

fn hidden_slider_has_disappeared(object: &HitObject, time_ms: i32, mods: i32) -> bool {
    has_hidden(mods)
        && matches!(object.kind, HitObjectKind::Slider { .. })
        && time_ms >= object.time
}

fn slider_snake_progress(
    object: &HitObject,
    time_ms: i32,
    preempt_ms: i32,
    fade_in_ms: i32,
) -> f64 {
    let HitObjectKind::Slider { .. } = object.kind else {
        return 1.0;
    };
    if time_ms >= object.time {
        return 1.0;
    }

    let visible_start = object.time - preempt_ms;
    let snake_start = (object.time - fade_in_ms).max(visible_start);
    let snake_duration = (object.time - snake_start).max(1);
    (f64::from(time_ms - snake_start) / f64::from(snake_duration)).clamp(0.0, 1.0)
}

#[derive(Debug, Clone, Copy)]
struct SliderBodyProgress {
    start: f64,
    end: f64,
    reverse: bool,
}

fn slider_body_progress(
    object: &HitObject,
    prepared_object: &PreparedHitObject,
    time_ms: i32,
    preempt_ms: i32,
    fade_in_ms: i32,
) -> SliderBodyProgress {
    if time_ms < object.time {
        let snake = slider_snake_progress(object, time_ms, preempt_ms, fade_in_ms);
        let eased = ((snake - 0.18) / 0.82).clamp(0.0, 1.0);
        return SliderBodyProgress {
            start: 0.0,
            end: eased,
            reverse: false,
        };
    }

    let clamped_time = time_ms.min(object.end_time);
    let Some((current, reverse)) = slider_ball_path_state(prepared_object, object, clamped_time)
    else {
        return SliderBodyProgress {
            start: 0.0,
            end: 1.0,
            reverse: false,
        };
    };

    if reverse {
        SliderBodyProgress {
            start: 0.0,
            end: current,
            reverse,
        }
    } else {
        SliderBodyProgress {
            start: current,
            end: 1.0,
            reverse,
        }
    }
}

fn slider_head_alpha(object: &HitObject, time_ms: i32, base_alpha: u8) -> u8 {
    let HitObjectKind::Slider { .. } = object.kind else {
        return base_alpha;
    };
    if time_ms <= object.time {
        return base_alpha;
    }
    if time_ms > object.end_time {
        return 0;
    }

    let fade = (1.0 - f64::from(time_ms - object.time) / f64::from(SLIDER_HEAD_ACTIVE_FADE_MS))
        .clamp(0.45, 1.0);
    (f64::from(base_alpha) * fade) as u8
}

fn slider_head_combo_alpha(object: &HitObject, time_ms: i32, base_alpha: u8) -> u8 {
    let HitObjectKind::Slider { .. } = object.kind else {
        return base_alpha;
    };
    if time_ms <= object.time {
        return base_alpha;
    }

    let fade = 1.0 - f64::from(time_ms - object.time) / f64::from(SLIDER_COMBO_FADE_MS);
    let fade = smoothstep(0.0, 1.0, fade.clamp(0.0, 1.0));
    (f64::from(base_alpha) * fade) as u8
}

fn slider_head_draw_position(
    prepared_object: &PreparedHitObject,
    object: &HitObject,
    start_x: f64,
    start_y: f64,
    time_ms: i32,
) -> (f64, f64) {
    if time_ms <= object.time {
        return (start_x, start_y);
    }
    if time_ms > object.end_time {
        return (start_x, start_y);
    }

    slider_ball_position(prepared_object, object, time_ms).unwrap_or((start_x, start_y))
}

fn approach_progress(object_time: i32, time_ms: i32, preempt_ms: i32) -> f64 {
    (f64::from(time_ms - (object_time - preempt_ms)) / f64::from(preempt_ms.max(1))).clamp(0.0, 1.0)
}

fn approach_circle_scale(progress: f64) -> f64 {
    1.0 + (1.0 - progress).clamp(0.0, 1.0) * 3.0
}

fn combo_color_for_object(beatmap: &Beatmap, object: &HitObject, alpha: u8) -> Color {
    let color = beatmap
        .combo_colors
        .get(object.combo_index % beatmap.combo_colors.len().max(1))
        .copied()
        .unwrap_or(ComboColor {
            r: 255,
            g: 192,
            b: 0,
        });
    Color::rgba(color.r, color.g, color.b, alpha)
}

fn draw_slider_body(
    canvas: &mut Canvas,
    skin_assets: &PreparedSkinAssets,
    prepared_object: &PreparedHitObject,
    radius: f64,
    alpha: u8,
    combo_color: Color,
    progress: SliderBodyProgress,
) -> bool {
    if alpha == 0 {
        return false;
    }
    let screen_points = &prepared_object.slider_screen_points;
    if screen_points.len() < 2 {
        return false;
    }

    let start_progress = progress.start.clamp(0.0, 1.0);
    let end_progress = progress.end.clamp(0.0, 1.0);
    if end_progress <= start_progress {
        return false;
    }

    let style = SliderBodyStyle::new(skin_assets, alpha, radius, combo_color);
    if start_progress <= 0.001
        && end_progress >= 0.999
        && !prepared_object.slider_body_pixels.is_empty()
    {
        canvas.blend_prepared_slider_pixels(&prepared_object.slider_body_pixels, style);
        draw_slider_path_guide(canvas, screen_points, style);
    } else {
        let sliced_points = polyline_slice_points(screen_points, start_progress, end_progress);
        if sliced_points.len() < 2 {
            return false;
        }
        canvas.draw_slider_body_distance_field(&sliced_points, style);
        draw_slider_path_guide(canvas, &sliced_points, style);
    }
    true
}

#[derive(Debug, Clone, Copy)]
struct SliderBodyStyle {
    border: Color,
    track: Color,
    guide_shadow: Color,
    guide: Color,
    border_start: f64,
    outer_radius: f64,
    edge_softness: f64,
    guide_thickness: f64,
}

impl SliderBodyStyle {
    fn new(skin_assets: &PreparedSkinAssets, alpha: u8, radius: f64, combo_color: Color) -> Self {
        let slider_border = skin_assets.slider_border;
        let track = skin_assets
            .slider_track_override
            .map(|slider_track| slider_track_color(slider_track, alpha))
            .unwrap_or_else(|| combo_color.with_alpha(alpha));
        Self {
            border: Color::rgba(slider_border.r, slider_border.g, slider_border.b, alpha),
            track,
            guide_shadow: Color::rgba(0, 0, 0, (f64::from(alpha) * 0.24).round() as u8),
            guide: Color::rgba(
                slider_border.r,
                slider_border.g,
                slider_border.b,
                (f64::from(alpha) * 0.62).round() as u8,
            ),
            border_start: radius * 0.78,
            outer_radius: radius,
            edge_softness: (radius * 0.055).clamp(0.75, 2.5),
            guide_thickness: (radius * 0.075).clamp(2.0, 5.0),
        }
    }

    fn color_at_distance(self, distance: f64) -> Color {
        if distance > self.outer_radius {
            return Color::rgba(0, 0, 0, 0);
        }

        let edge_alpha = ((self.outer_radius - distance) / self.edge_softness).clamp(0.0, 1.0);
        if distance >= self.border_start {
            let border_alpha = f64::from(self.border.a) * edge_alpha;
            return self.border.with_alpha(border_alpha.round() as u8);
        }

        self.track
    }
}

fn draw_slider_path_guide(canvas: &mut Canvas, points: &[(f64, f64)], style: SliderBodyStyle) {
    if points.len() < 2 || style.guide.a == 0 {
        return;
    }
    canvas.stroke_polyline(points, style.guide_thickness + 1.5, style.guide_shadow);
    canvas.stroke_polyline(points, style.guide_thickness, style.guide);
}

fn slider_track_color(color: ComboColor, alpha: u8) -> Color {
    let brightness = u16::from(color.r) + u16::from(color.g) + u16::from(color.b);
    let track_alpha = if brightness <= 45 {
        (f64::from(alpha) * 0.62) as u8
    } else {
        alpha
    };
    Color::rgba(color.r, color.g, color.b, track_alpha)
}

fn draw_slider_ball(
    canvas: &mut Canvas,
    skin_assets: &PreparedSkinAssets,
    prepared_object: &PreparedHitObject,
    object: &HitObject,
    time_ms: i32,
    radius: f64,
    alpha: u8,
) {
    if alpha == 0 {
        return;
    }
    let HitObjectKind::Slider { repeat_count, .. } = object.kind else {
        return;
    };
    if prepared_object.slider_screen_points.len() < 2
        || time_ms < object.time
        || time_ms > object.end_time
    {
        return;
    }

    let span = (object.end_time - object.time).max(1);
    let repeats = repeat_count.max(1);
    let repeat_span = span as f64 / f64::from(repeats);
    let elapsed = (time_ms - object.time).clamp(0, span) as f64;
    let repeat_index = (elapsed / repeat_span).floor().min(f64::from(repeats - 1)) as i32;
    let mut progress = (elapsed - repeat_span * f64::from(repeat_index)) / repeat_span;
    if repeat_index % 2 == 1 {
        progress = 1.0 - progress;
    }

    let (x, y) = point_along_polyline(&prepared_object.slider_screen_points, progress);
    if let Some(slider_ball) = skin_assets.slider_ball.as_ref() {
        canvas.draw_centered_image_native(slider_ball, x, y, alpha);
    } else {
        canvas.fill_circle(x, y, radius * 0.55, Color::rgba(255, 255, 255, alpha));
    }
}

fn draw_slider_follow_circle(
    canvas: &mut Canvas,
    skin_assets: &PreparedSkinAssets,
    prepared_object: &PreparedHitObject,
    object: &HitObject,
    time_ms: i32,
    radius: f64,
) {
    let Some((x, y)) = slider_ball_position(prepared_object, object, time_ms) else {
        return;
    };
    let alpha = slider_active_alpha(object, time_ms, 110);
    if alpha == 0 {
        return;
    }

    if let Some(follow_circle) = skin_assets.slider_follow_circle.as_ref() {
        canvas.draw_centered_image_native(follow_circle, x, y, alpha);
    } else {
        canvas.stroke_circle(
            x,
            y,
            radius * 1.85,
            4.0,
            Color::rgba(255, 255, 255, (f64::from(alpha) * 0.5) as u8),
        );
    }
}

fn draw_slider_score_points(
    canvas: &mut Canvas,
    skin_assets: &PreparedSkinAssets,
    prepared_object: &PreparedHitObject,
    object: &HitObject,
    time_ms: i32,
    alpha: u8,
    snake_progress: f64,
) {
    if alpha == 0 {
        return;
    }
    let HitObjectKind::Slider { repeat_count, .. } = object.kind else {
        return;
    };
    if prepared_object.slider_screen_points.len() < 2 || time_ms > object.end_time + 120 {
        return;
    }

    let span = (object.end_time - object.time).max(1);
    let repeats = repeat_count.max(1);
    let tick_count = ((span / 140).clamp(1, 18) * repeats).clamp(1, 32);
    for tick_index in 1..=tick_count {
        let path_progress = f64::from(tick_index) / f64::from(tick_count + 1);
        let tick_time = object.time + (f64::from(span) * path_progress).round() as i32;
        if time_ms < object.time {
            if path_progress > snake_progress {
                continue;
            }
            let intro_alpha = ((f64::from(time_ms - (object.time - 260)) / 260.0).clamp(0.0, 1.0)
                * f64::from(alpha)
                * 0.58) as u8;
            if intro_alpha == 0 {
                continue;
            }
            let (x, y) = point_along_polyline(&prepared_object.slider_screen_points, path_progress);
            if let Some(score_point) = skin_assets.slider_score_point.as_ref() {
                canvas.draw_centered_image_native(score_point, x, y, intro_alpha);
            } else {
                canvas.fill_circle(x, y, 4.0, Color::rgba(255, 255, 255, intro_alpha));
            }
            continue;
        }

        let age = time_ms - tick_time;
        if !(0..=120).contains(&age) {
            continue;
        }
        let tick_alpha = ((1.0 - f64::from(age) / 120.0).clamp(0.0, 1.0) * f64::from(alpha)) as u8;
        if tick_alpha == 0 {
            continue;
        }

        let repeat_index = ((tick_time - object.time).clamp(0, span) as f64
            / (f64::from(span) / f64::from(repeats)))
        .floor()
        .min(f64::from(repeats - 1)) as i32;
        let progress = if repeat_index % 2 == 1 {
            1.0 - path_progress
        } else {
            path_progress
        };
        let (x, y) = point_along_polyline(&prepared_object.slider_screen_points, progress);
        if let Some(score_point) = skin_assets.slider_score_point.as_ref() {
            canvas.draw_centered_image_native(score_point, x, y, tick_alpha);
        } else {
            canvas.fill_circle(x, y, 4.0, Color::rgba(255, 255, 255, tick_alpha));
        }
    }
}

fn slider_ball_position(
    prepared_object: &PreparedHitObject,
    object: &HitObject,
    time_ms: i32,
) -> Option<(f64, f64)> {
    let (progress, _) = slider_ball_path_state(prepared_object, object, time_ms)?;
    Some(point_along_polyline(
        &prepared_object.slider_screen_points,
        progress,
    ))
}

fn slider_ball_path_progress(
    prepared_object: &PreparedHitObject,
    object: &HitObject,
    time_ms: i32,
) -> Option<f64> {
    slider_ball_path_state(prepared_object, object, time_ms).map(|(progress, _)| progress)
}

fn slider_ball_path_state(
    prepared_object: &PreparedHitObject,
    object: &HitObject,
    time_ms: i32,
) -> Option<(f64, bool)> {
    let HitObjectKind::Slider { repeat_count, .. } = object.kind else {
        return None;
    };
    if prepared_object.slider_screen_points.len() < 2
        || time_ms < object.time
        || time_ms > object.end_time
    {
        return None;
    }

    let span = (object.end_time - object.time).max(1);
    let repeats = repeat_count.max(1);
    let repeat_span = span as f64 / f64::from(repeats);
    let elapsed = (time_ms - object.time).clamp(0, span) as f64;
    let repeat_index = (elapsed / repeat_span).floor().min(f64::from(repeats - 1)) as i32;
    let mut progress = (elapsed - repeat_span * f64::from(repeat_index)) / repeat_span;
    let reverse = repeat_index % 2 == 1;
    if reverse {
        progress = 1.0 - progress;
    }

    Some((progress, reverse))
}

fn slider_active_alpha(object: &HitObject, time_ms: i32, fade_ms: i32) -> u8 {
    if time_ms < object.time || time_ms > object.end_time {
        return 0;
    }
    let fade_in = f64::from(time_ms - object.time) / f64::from(fade_ms.max(1));
    let fade_out = f64::from(object.end_time - time_ms) / f64::from(fade_ms.max(1));
    (fade_in.min(fade_out).clamp(0.0, 1.0) * 180.0) as u8
}

#[derive(Debug, Clone, Copy)]
enum SliderReverseEnd {
    Head,
    Tail,
}

fn draw_reverse_arrow(
    canvas: &mut Canvas,
    skin_assets: &PreparedSkinAssets,
    prepared_object: &PreparedHitObject,
    end: SliderReverseEnd,
    alpha: u8,
) {
    if alpha == 0 {
        return;
    }
    let Some(reverse_arrow) = skin_assets.reverse_arrow.as_ref() else {
        return;
    };
    let Some((x, y, angle)) = slider_reverse_arrow_pose(prepared_object, end) else {
        return;
    };
    canvas.draw_centered_image_rotated(reverse_arrow, x, y, angle, alpha);
}

fn slider_reverse_arrow_pose(
    prepared_object: &PreparedHitObject,
    end: SliderReverseEnd,
) -> Option<(f64, f64, f64)> {
    let points = &prepared_object.slider_screen_points;
    if points.len() < 2 {
        return None;
    }

    match end {
        SliderReverseEnd::Head => {
            let start = points[0];
            let next = first_distinct_neighbor(points.iter().copied().skip(1), start)?;
            let angle = (next.1 - start.1).atan2(next.0 - start.0);
            Some((start.0, start.1, angle))
        }
        SliderReverseEnd::Tail => {
            let end = *points.last()?;
            let previous = first_distinct_neighbor(points.iter().rev().skip(1).copied(), end)?;
            let angle = (previous.1 - end.1).atan2(previous.0 - end.0);
            Some((end.0, end.1, angle))
        }
    }
}

fn first_distinct_neighbor(
    points: impl Iterator<Item = (f64, f64)>,
    origin: (f64, f64),
) -> Option<(f64, f64)> {
    for point in points {
        if distance(point, origin) > 0.5 {
            return Some(point);
        }
    }
    None
}

fn point_along_polyline(points: &[(f64, f64)], progress: f64) -> (f64, f64) {
    if points.is_empty() {
        return (0.0, 0.0);
    }
    if points.len() == 1 {
        return points[0];
    }
    let total_length: f64 = points
        .windows(2)
        .map(|pair| distance(pair[0], pair[1]))
        .sum();
    if total_length <= 0.001 {
        return points[0];
    }
    let mut remaining = total_length * progress.clamp(0.0, 1.0);
    for pair in points.windows(2) {
        let segment_length = distance(pair[0], pair[1]);
        if remaining <= segment_length {
            let t = if segment_length <= 0.001 {
                0.0
            } else {
                remaining / segment_length
            };
            return (lerp(pair[0].0, pair[1].0, t), lerp(pair[0].1, pair[1].1, t));
        }
        remaining -= segment_length;
    }
    *points.last().unwrap_or(&points[0])
}

fn polyline_prefix_points(points: &[(f64, f64)], progress: f64) -> Vec<(f64, f64)> {
    if points.len() <= 1 {
        return points.to_vec();
    }

    let clamped_progress = progress.clamp(0.0, 1.0);
    if clamped_progress <= 0.0 {
        return vec![points[0]];
    }
    if clamped_progress >= 1.0 {
        return points.to_vec();
    }

    let total_length: f64 = points
        .windows(2)
        .map(|pair| distance(pair[0], pair[1]))
        .sum();
    if total_length <= 0.001 {
        return points.to_vec();
    }

    let mut prefix = vec![points[0]];
    let mut remaining = total_length * clamped_progress;
    for pair in points.windows(2) {
        let segment_length = distance(pair[0], pair[1]);
        if segment_length <= 0.001 {
            continue;
        }
        if remaining >= segment_length {
            prefix.push(pair[1]);
            remaining -= segment_length;
            continue;
        }
        let t = remaining / segment_length;
        prefix.push((lerp(pair[0].0, pair[1].0, t), lerp(pair[0].1, pair[1].1, t)));
        break;
    }

    prefix
}

fn polyline_slice_points(
    points: &[(f64, f64)],
    start_progress: f64,
    end_progress: f64,
) -> Vec<(f64, f64)> {
    let start = start_progress.clamp(0.0, 1.0);
    let end = end_progress.clamp(0.0, 1.0);
    if end <= start || points.len() <= 1 {
        return Vec::new();
    }

    let mut sliced = polyline_prefix_points(points, end);
    if start <= 0.0 || sliced.len() <= 1 {
        return sliced;
    }

    let start_point = point_along_polyline(points, start);
    let total_length: f64 = points
        .windows(2)
        .map(|pair| distance(pair[0], pair[1]))
        .sum();
    let mut remaining = total_length * start;
    let mut segment_index = 0usize;
    for pair in points.windows(2) {
        let segment_length = distance(pair[0], pair[1]);
        if remaining <= segment_length {
            break;
        }
        remaining -= segment_length;
        segment_index += 1;
    }

    let mut output = Vec::with_capacity(sliced.len());
    output.push(start_point);
    for point in sliced.drain(..).skip(segment_index + 1) {
        output.push(point);
    }
    if output.len() == 1 {
        output.push(*sliced.last().unwrap_or(&start_point));
    }
    output
}

fn slider_points(object: &HitObject, curve: &str) -> Vec<(f64, f64)> {
    let control_points = slider_control_points(object, curve);
    if control_points.len() < 2 {
        return control_points;
    }

    match curve.split_once('|').map(|(kind, _)| kind).unwrap_or("") {
        "B" => sample_bezier_chain(&control_points),
        "L" | "C" => control_points,
        "P" => sample_perfect_curve(&control_points).unwrap_or(control_points),
        _ => control_points,
    }
}

fn slider_control_points(object: &HitObject, curve: &str) -> Vec<(f64, f64)> {
    let mut points = vec![(object.stacked_x, object.stacked_y)];
    let stack_offset_x = object.stacked_x - f64::from(object.x);
    let stack_offset_y = object.stacked_y - f64::from(object.y);
    for raw_point in curve.split('|').skip(1) {
        let Some((x, y)) = raw_point.split_once(':') else {
            continue;
        };
        let Ok(x) = x.parse::<f64>() else {
            continue;
        };
        let Ok(y) = y.parse::<f64>() else {
            continue;
        };
        points.push((x + stack_offset_x, y + stack_offset_y));
    }
    points
}

fn sample_bezier_chain(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut output = Vec::new();
    let mut segment = Vec::new();
    for &point in points {
        if segment.last() == Some(&point) && segment.len() > 1 {
            append_bezier_segment(&mut output, &segment);
            segment.clear();
        }
        segment.push(point);
    }
    append_bezier_segment(&mut output, &segment);
    output
}

fn append_bezier_segment(output: &mut Vec<(f64, f64)>, points: &[(f64, f64)]) {
    if points.len() < 2 {
        return;
    }
    let steps = ((points.len() - 1) * 18).clamp(12, 72);
    for step in 0..=steps {
        let t = step as f64 / steps as f64;
        let point = de_casteljau(points, t);
        if output
            .last()
            .is_none_or(|last| distance(*last, point) > 0.5)
        {
            output.push(point);
        }
    }
}

fn de_casteljau(points: &[(f64, f64)], t: f64) -> (f64, f64) {
    let mut points = points.to_vec();
    for len in (1..points.len()).rev() {
        for index in 0..len {
            points[index] = (
                lerp(points[index].0, points[index + 1].0, t),
                lerp(points[index].1, points[index + 1].1, t),
            );
        }
    }
    points[0]
}

fn sample_perfect_curve(points: &[(f64, f64)]) -> Option<Vec<(f64, f64)>> {
    if points.len() < 3 {
        return None;
    }
    let (a, b, c) = (points[0], points[1], points[2]);
    let circle = circle_from_points(a, b, c)?;
    let start_angle = (a.1 - circle.center.1).atan2(a.0 - circle.center.0);
    let mid_angle = (b.1 - circle.center.1).atan2(b.0 - circle.center.0);
    let end_angle = (c.1 - circle.center.1).atan2(c.0 - circle.center.0);
    let sweep = arc_sweep_through(start_angle, mid_angle, end_angle);
    let steps = ((circle.radius * sweep.abs()) / 6.0)
        .ceil()
        .clamp(12.0, 96.0) as usize;
    let mut output = Vec::with_capacity(steps + 1);
    for step in 0..=steps {
        let angle = start_angle + sweep * step as f64 / steps as f64;
        output.push((
            circle.center.0 + circle.radius * angle.cos(),
            circle.center.1 + circle.radius * angle.sin(),
        ));
    }
    Some(output)
}

#[derive(Debug, Clone, Copy)]
struct Circle {
    center: (f64, f64),
    radius: f64,
}

fn circle_from_points(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> Option<Circle> {
    let d = 2.0 * (a.0 * (b.1 - c.1) + b.0 * (c.1 - a.1) + c.0 * (a.1 - b.1));
    if d.abs() < 0.001 {
        return None;
    }
    let a_sq = a.0 * a.0 + a.1 * a.1;
    let b_sq = b.0 * b.0 + b.1 * b.1;
    let c_sq = c.0 * c.0 + c.1 * c.1;
    let center = (
        (a_sq * (b.1 - c.1) + b_sq * (c.1 - a.1) + c_sq * (a.1 - b.1)) / d,
        (a_sq * (c.0 - b.0) + b_sq * (a.0 - c.0) + c_sq * (b.0 - a.0)) / d,
    );
    Some(Circle {
        center,
        radius: distance(center, a),
    })
}

fn arc_sweep_through(start: f64, mid: f64, end: f64) -> f64 {
    let ccw = normalize_angle(end - start);
    let mid_ccw = normalize_angle(mid - start);
    if mid_ccw <= ccw {
        ccw
    } else {
        -normalize_angle(start - end)
    }
}

fn draw_circle_with_skin(
    canvas: &mut Canvas,
    skin_assets: &PreparedSkinAssets,
    x: f64,
    y: f64,
    radius: f64,
    alpha: u8,
    fallback_fill: Color,
) {
    if let Some(hitcircle) = skin_assets.hitcircle.as_ref() {
        canvas.draw_centered_image_tinted(hitcircle, x, y, fallback_fill, alpha);
        if let Some(overlay) = skin_assets.hitcircle_overlay.as_ref() {
            canvas.draw_centered_image_native(overlay, x, y, alpha);
        }
    } else {
        canvas.fill_circle(x, y, radius, fallback_fill);
        canvas.stroke_circle(x, y, radius, 4.0, Color::rgba(255, 255, 255, alpha));
    }
}

fn draw_combo_number(
    canvas: &mut Canvas,
    skin_assets: &PreparedSkinAssets,
    x: f64,
    y: f64,
    radius: f64,
    combo_number: u32,
    alpha: u8,
) {
    let digits: Vec<usize> = combo_number
        .to_string()
        .bytes()
        .filter_map(|byte| byte.checked_sub(b'0').map(usize::from))
        .filter(|&digit| digit < 10)
        .collect();
    if digits.is_empty() || skin_assets.default_digits.is_empty() {
        return;
    }

    let spacing = radius * 0.34;
    let total_width = spacing * digits.len().saturating_sub(1) as f64;
    for (index, digit) in digits.iter().enumerate() {
        let Some(image) = skin_assets
            .default_digits
            .get(*digit)
            .and_then(Option::as_ref)
        else {
            continue;
        };
        let digit_x = x - total_width / 2.0 + index as f64 * spacing;
        canvas.draw_centered_image_native(image, digit_x, y, alpha);
    }
}

fn draw_approach_circle(
    canvas: &mut Canvas,
    skin_assets: &PreparedSkinAssets,
    x: f64,
    y: f64,
    diameter: f64,
    alpha: u8,
) {
    if let Some(approach_circle) = skin_assets.approach_circle.as_ref() {
        let scale = (diameter * 2.0 / f64::from(approach_circle.width())).clamp(0.2, 1.0);
        canvas.draw_centered_image_scaled(
            approach_circle,
            x,
            y,
            scale,
            (alpha as f64 * 0.75) as u8,
        );
    } else {
        canvas.stroke_circle(
            x,
            y,
            diameter,
            3.0,
            Color::rgba(255, 255, 255, (alpha as f64 * 0.65) as u8),
        );
    }
}

fn draw_cursor_asset(
    canvas: &mut Canvas,
    skin_assets: &PreparedSkinAssets,
    x: f64,
    y: f64,
) -> bool {
    if let Some(cursor) = skin_assets.cursor.as_ref() {
        canvas.draw_centered_image_native(cursor, x, y, 255);
        true
    } else {
        false
    }
}

fn osu_circle_radius(circle_size: f64) -> f64 {
    (54.4 - 4.48 * circle_size).max(8.0)
}

#[derive(Debug, Clone, Copy)]
struct PlayfieldTransform {
    scale: f64,
    offset_x: f64,
    offset_y: f64,
}

impl PlayfieldTransform {
    fn new(width: u32, height: u32) -> Self {
        let scale = (f64::from(width) / OSU_PLAYFIELD_WIDTH)
            .min(f64::from(height) / OSU_PLAYFIELD_HEIGHT)
            * 0.86;
        let playfield_width = OSU_PLAYFIELD_WIDTH * scale;
        let playfield_height = OSU_PLAYFIELD_HEIGHT * scale;
        Self {
            scale,
            offset_x: (f64::from(width) - playfield_width) / 2.0,
            offset_y: (f64::from(height) - playfield_height) / 2.0,
        }
    }

    fn map(self, x: f64, y: f64) -> (f64, f64) {
        (
            self.offset_x + x * self.scale,
            self.offset_y + y * self.scale,
        )
    }
}

#[derive(Debug, Clone)]
struct Canvas {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Canvas {
    fn new(width: u32, height: u32) -> Result<Self, String> {
        let len = usize::try_from(u64::from(width) * u64::from(height) * 3)
            .map_err(|_| "image dimensions are too large".to_string())?;
        Ok(Self {
            width,
            height,
            pixels: vec![0; len],
        })
    }

    fn from_pixels(width: u32, height: u32, pixels: Vec<u8>) -> Self {
        Self {
            width,
            height,
            pixels,
        }
    }

    fn clear(&mut self, color: Color) {
        for pixel in self.pixels.chunks_exact_mut(3) {
            pixel[0] = color.r;
            pixel[1] = color.g;
            pixel[2] = color.b;
        }
    }

    fn copy_from(&mut self, other: &Canvas) {
        self.pixels.copy_from_slice(&other.pixels);
    }

    fn draw_hline(&mut self, x0: i32, x1: i32, y: i32, color: Color) {
        if y < 0 || y >= self.height as i32 {
            return;
        }
        let start_x = x0.max(0);
        let end_x = x1.min(self.width as i32 - 1);
        if start_x > end_x {
            return;
        }
        let mut index = ((y as u32 * self.width + start_x as u32) * 3) as usize;
        for _ in start_x..=end_x {
            self.blend_pixel_at_index(index, color);
            index += 3;
        }
    }

    fn fill_rect(&mut self, x: i32, y: i32, width: i32, height: i32, color: Color) {
        let start_x = x.max(0);
        let end_x = (x + width).min(self.width as i32);
        let start_y = y.max(0);
        let end_y = (y + height).min(self.height as i32);
        if start_x >= end_x || start_y >= end_y {
            return;
        }

        for py in start_y..end_y {
            let mut index = ((py as u32 * self.width + start_x as u32) * 3) as usize;
            for _ in start_x..end_x {
                self.blend_pixel_at_index(index, color);
                index += 3;
            }
        }
    }

    fn stroke_rect(
        &mut self,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        thickness: i32,
        color: Color,
    ) {
        self.fill_rect(x, y, width, thickness, color);
        self.fill_rect(x, y + height - thickness, width, thickness, color);
        self.fill_rect(x, y, thickness, height, color);
        self.fill_rect(x + width - thickness, y, thickness, height, color);
    }

    fn fill_circle(&mut self, cx: f64, cy: f64, radius: f64, color: Color) {
        let min_x = ((cx - radius).floor() as i32).max(0);
        let max_x = ((cx + radius).ceil() as i32).min(self.width as i32 - 1);
        let min_y = ((cy - radius).floor() as i32).max(0);
        let max_y = ((cy + radius).ceil() as i32).min(self.height as i32 - 1);
        if min_x > max_x || min_y > max_y {
            return;
        }

        let radius_sq = radius * radius;
        for y in min_y..=max_y {
            let mut index = ((y as u32 * self.width + min_x as u32) * 3) as usize;
            for x in min_x..=max_x {
                let dx = x as f64 + 0.5 - cx;
                let dy = y as f64 + 0.5 - cy;
                if dx * dx + dy * dy <= radius_sq {
                    self.blend_pixel_at_index(index, color);
                }
                index += 3;
            }
        }
    }

    fn stroke_circle(&mut self, cx: f64, cy: f64, radius: f64, thickness: f64, color: Color) {
        let outer = radius + thickness / 2.0;
        let inner = (radius - thickness / 2.0).max(0.0);
        let outer_sq = outer * outer;
        let inner_sq = inner * inner;
        let min_x = ((cx - outer).floor() as i32).max(0);
        let max_x = ((cx + outer).ceil() as i32).min(self.width as i32 - 1);
        let min_y = ((cy - outer).floor() as i32).max(0);
        let max_y = ((cy + outer).ceil() as i32).min(self.height as i32 - 1);
        if min_x > max_x || min_y > max_y {
            return;
        }

        for y in min_y..=max_y {
            let mut index = ((y as u32 * self.width + min_x as u32) * 3) as usize;
            for x in min_x..=max_x {
                let dx = x as f64 + 0.5 - cx;
                let dy = y as f64 + 0.5 - cy;
                let distance_sq = dx * dx + dy * dy;
                if distance_sq <= outer_sq && distance_sq >= inner_sq {
                    self.blend_pixel_at_index(index, color);
                }
                index += 3;
            }
        }
    }

    fn stroke_polyline(&mut self, points: &[(f64, f64)], thickness: f64, color: Color) {
        for pair in points.windows(2) {
            self.stroke_line(pair[0], pair[1], thickness, color);
        }
    }

    fn stroke_polyline_closed(&mut self, points: &[(f64, f64)], thickness: f64, color: Color) {
        self.stroke_polyline(points, thickness, color);
        if let (Some(first), Some(last)) = (points.first(), points.last()) {
            self.stroke_line(*last, *first, thickness, color);
        }
    }

    fn fill_polygon(&mut self, points: &[(f64, f64)], color: Color) {
        if points.len() < 3 || color.a == 0 {
            return;
        }

        let min_y = points
            .iter()
            .map(|point| point.1)
            .fold(f64::INFINITY, f64::min)
            .floor()
            .max(0.0) as i32;
        let max_y = points
            .iter()
            .map(|point| point.1)
            .fold(f64::NEG_INFINITY, f64::max)
            .ceil()
            .min(f64::from(self.height) - 1.0) as i32;
        if min_y > max_y {
            return;
        }

        let mut intersections = Vec::with_capacity(points.len());
        for y in min_y..=max_y {
            intersections.clear();
            let scan_y = f64::from(y) + 0.5;
            for index in 0..points.len() {
                let a = points[index];
                let b = points[(index + 1) % points.len()];
                if (a.1 <= scan_y && b.1 > scan_y) || (b.1 <= scan_y && a.1 > scan_y) {
                    let t = (scan_y - a.1) / (b.1 - a.1);
                    intersections.push(lerp(a.0, b.0, t));
                }
            }
            intersections.sort_by(f64::total_cmp);

            for pair in intersections.chunks_exact(2) {
                let x0 = pair[0].ceil() as i32;
                let x1 = pair[1].floor() as i32;
                self.draw_hline(x0, x1, y, color);
            }
        }
    }

    fn stroke_line(&mut self, start: (f64, f64), end: (f64, f64), thickness: f64, color: Color) {
        let radius = (thickness / 2.0).max(0.5);
        let min_x = ((start.0.min(end.0) - radius).floor() as i32).max(0);
        let max_x = ((start.0.max(end.0) + radius).ceil() as i32).min(self.width as i32 - 1);
        let min_y = ((start.1.min(end.1) - radius).floor() as i32).max(0);
        let max_y = ((start.1.max(end.1) + radius).ceil() as i32).min(self.height as i32 - 1);
        if min_x > max_x || min_y > max_y {
            return;
        }

        let length_sq = distance_squared(start, end);
        let radius_sq = radius * radius;
        for y in min_y..=max_y {
            let mut index = ((y as u32 * self.width + min_x as u32) * 3) as usize;
            for x in min_x..=max_x {
                let point = (x as f64 + 0.5, y as f64 + 0.5);
                let distance_sq_to_segment = if length_sq <= 0.001 {
                    distance_squared(point, start)
                } else {
                    let t = (((point.0 - start.0) * (end.0 - start.0)
                        + (point.1 - start.1) * (end.1 - start.1))
                        / length_sq)
                        .clamp(0.0, 1.0);
                    let projection = (
                        start.0 + (end.0 - start.0) * t,
                        start.1 + (end.1 - start.1) * t,
                    );
                    distance_squared(point, projection)
                };
                if distance_sq_to_segment <= radius_sq {
                    self.blend_pixel_at_index(index, color);
                }
                index += 3;
            }
        }
    }

    fn draw_slider_body_distance_field(&mut self, points: &[(f64, f64)], style: SliderBodyStyle) {
        if points.len() < 2 {
            return;
        }

        let radius = style.outer_radius.max(0.5);
        let min_x = (points
            .iter()
            .map(|point| point.0)
            .fold(f64::INFINITY, f64::min)
            - radius)
            .floor()
            .max(0.0) as i32;
        let max_x = (points
            .iter()
            .map(|point| point.0)
            .fold(f64::NEG_INFINITY, f64::max)
            + radius)
            .ceil()
            .min(f64::from(self.width) - 1.0) as i32;
        let min_y = (points
            .iter()
            .map(|point| point.1)
            .fold(f64::INFINITY, f64::min)
            - radius)
            .floor()
            .max(0.0) as i32;
        let max_y = (points
            .iter()
            .map(|point| point.1)
            .fold(f64::NEG_INFINITY, f64::max)
            + radius)
            .ceil()
            .min(f64::from(self.height) - 1.0) as i32;
        if min_x > max_x || min_y > max_y {
            return;
        }

        let radius_sq = radius * radius;
        for y in min_y..=max_y {
            let mut index = ((y as u32 * self.width + min_x as u32) * 3) as usize;
            for x in min_x..=max_x {
                let point = (x as f64 + 0.5, y as f64 + 0.5);
                let distance_sq_to_path = distance_squared_to_polyline(point, points);
                if distance_sq_to_path <= radius_sq {
                    self.blend_pixel_at_index(
                        index,
                        style.color_at_distance(distance_sq_to_path.sqrt()),
                    );
                }
                index += 3;
            }
        }
    }

    fn draw_cover_image(&mut self, image: &DynamicImage, darken: f64) {
        let (source_width, source_height) = image.dimensions();
        if source_width == 0 || source_height == 0 || self.width == 0 || self.height == 0 {
            return;
        }

        let scale = (f64::from(self.width) / f64::from(source_width))
            .max(f64::from(self.height) / f64::from(source_height));
        let visible_source_width = f64::from(self.width) / scale;
        let visible_source_height = f64::from(self.height) / scale;
        let source_left = (f64::from(source_width) - visible_source_width) / 2.0;
        let source_top = (f64::from(source_height) - visible_source_height) / 2.0;
        let rgb = image.to_rgb8();
        let shade = (1.0 - darken).clamp(0.0, 1.0);

        for y in 0..self.height {
            let source_y = (source_top + f64::from(y) / scale)
                .floor()
                .clamp(0.0, f64::from(source_height - 1)) as u32;
            for x in 0..self.width {
                let source_x = (source_left + f64::from(x) / scale)
                    .floor()
                    .clamp(0.0, f64::from(source_width - 1)) as u32;
                let pixel = rgb.get_pixel(source_x, source_y);
                let index = ((y * self.width + x) * 3) as usize;
                self.pixels[index] = (f64::from(pixel[0]) * shade).round() as u8;
                self.pixels[index + 1] = (f64::from(pixel[1]) * shade).round() as u8;
                self.pixels[index + 2] = (f64::from(pixel[2]) * shade).round() as u8;
            }
        }
    }

    fn darken_outside_soft_circle(
        &mut self,
        center_x: f64,
        center_y: f64,
        inner_radius: f64,
        outer_radius: f64,
        outside_shade: f64,
    ) {
        let inner_radius = inner_radius.max(0.0);
        let outer_radius = outer_radius.max(inner_radius + 1.0);
        let outside_shade = outside_shade.clamp(0.0, 1.0);
        let inner_radius_sq = inner_radius * inner_radius;
        let outer_radius_sq = outer_radius * outer_radius;
        for y in 0..self.height {
            let dy = f64::from(y) + 0.5 - center_y;
            let dy_sq = dy * dy;
            if dy_sq >= outer_radius_sq {
                self.multiply_row_range(y, 0, self.width, outside_shade);
                continue;
            }

            let outer_dx = (outer_radius_sq - dy_sq).sqrt();
            let outer_left = (center_x - outer_dx).floor().max(0.0) as u32;
            let outer_right = (center_x + outer_dx).ceil().min(f64::from(self.width)) as u32;
            self.multiply_row_range(y, 0, outer_left, outside_shade);
            self.multiply_row_range(y, outer_right, self.width, outside_shade);

            let (inner_left, inner_right) = if dy_sq < inner_radius_sq {
                let inner_dx = (inner_radius_sq - dy_sq).sqrt();
                (
                    (center_x - inner_dx)
                        .ceil()
                        .clamp(0.0, f64::from(self.width)) as u32,
                    (center_x + inner_dx)
                        .floor()
                        .clamp(0.0, f64::from(self.width)) as u32,
                )
            } else {
                let center = center_x.round().clamp(0.0, f64::from(self.width)) as u32;
                (center, center)
            };

            self.darken_soft_edge_row(
                y,
                outer_left,
                inner_left,
                center_x,
                center_y,
                inner_radius,
                outer_radius,
                outside_shade,
            );
            self.darken_soft_edge_row(
                y,
                inner_right,
                outer_right,
                center_x,
                center_y,
                inner_radius,
                outer_radius,
                outside_shade,
            );
        }
    }

    fn darken_soft_edge_row(
        &mut self,
        y: u32,
        start_x: u32,
        end_x: u32,
        center_x: f64,
        center_y: f64,
        inner_radius: f64,
        outer_radius: f64,
        outside_shade: f64,
    ) {
        if start_x >= end_x {
            return;
        }

        let dy = f64::from(y) + 0.5 - center_y;
        let dy_sq = dy * dy;
        let mut index = ((y * self.width + start_x) * 3) as usize;
        for x in start_x..end_x {
            let dx = f64::from(x) + 0.5 - center_x;
            let distance = (dx * dx + dy_sq).sqrt();
            let edge = (distance - inner_radius) / (outer_radius - inner_radius).max(1.0);
            let shade = lerp(1.0, outside_shade, edge.clamp(0.0, 1.0));
            self.multiply_pixel_at_index(index, shade_factor(shade));
            index += 3;
        }
    }

    fn multiply_row_range(&mut self, y: u32, start_x: u32, end_x: u32, shade: f64) {
        if start_x >= end_x || y >= self.height || shade >= 0.999 {
            return;
        }
        let shade = shade_factor(shade);
        if shade >= 256 {
            return;
        }
        let start_x = start_x.min(self.width);
        let end_x = end_x.min(self.width);
        let mut index = ((y * self.width + start_x) * 3) as usize;
        for _ in start_x..end_x {
            self.multiply_pixel_at_index(index, shade);
            index += 3;
        }
    }

    fn multiply_pixel_at_index(&mut self, index: usize, shade: u16) {
        if shade == 0 {
            self.pixels[index] = 0;
            self.pixels[index + 1] = 0;
            self.pixels[index + 2] = 0;
        } else {
            self.pixels[index] = shade_channel(self.pixels[index], shade);
            self.pixels[index + 1] = shade_channel(self.pixels[index + 1], shade);
            self.pixels[index + 2] = shade_channel(self.pixels[index + 2], shade);
        }
    }

    fn draw_centered_image_native(
        &mut self,
        image: &RgbaImage,
        center_x: f64,
        center_y: f64,
        alpha: u8,
    ) {
        let source_width = image.width();
        let source_height = image.height();
        if source_width == 0 || source_height == 0 || alpha == 0 {
            return;
        }

        let left = (center_x - f64::from(source_width) / 2.0).floor() as i32;
        let top = (center_y - f64::from(source_height) / 2.0).floor() as i32;
        let start_x = 0.max(-left);
        let end_x = (source_width as i32).min(self.width as i32 - left);
        let start_y = 0.max(-top);
        let end_y = (source_height as i32).min(self.height as i32 - top);
        if start_x >= end_x || start_y >= end_y {
            return;
        }

        let source = image.as_raw();
        for y in start_y..end_y {
            let mut source_index = ((y as u32 * source_width + start_x as u32) * 4) as usize;
            let mut target_index =
                (((top + y) as u32 * self.width + (left + start_x) as u32) * 3) as usize;
            for _ in start_x..end_x {
                self.blend_rgba_at_index(
                    target_index,
                    source[source_index],
                    source[source_index + 1],
                    source[source_index + 2],
                    source[source_index + 3],
                    alpha,
                );
                source_index += 4;
                target_index += 3;
            }
        }
    }

    fn draw_centered_image_rotated(
        &mut self,
        image: &RgbaImage,
        center_x: f64,
        center_y: f64,
        angle: f64,
        alpha: u8,
    ) {
        let source_width = image.width();
        let source_height = image.height();
        if source_width == 0 || source_height == 0 || alpha == 0 {
            return;
        }

        let half_width = f64::from(source_width) / 2.0;
        let half_height = f64::from(source_height) / 2.0;
        let radius = half_width.hypot(half_height).ceil();
        let min_x = (center_x - radius).floor().max(0.0) as i32;
        let max_x = (center_x + radius).ceil().min(f64::from(self.width) - 1.0) as i32;
        let min_y = (center_y - radius).floor().max(0.0) as i32;
        let max_y = (center_y + radius).ceil().min(f64::from(self.height) - 1.0) as i32;
        if min_x > max_x || min_y > max_y {
            return;
        }

        let cos = angle.cos();
        let sin = angle.sin();
        for y in min_y..=max_y {
            let mut target_index = ((y as u32 * self.width + min_x as u32) * 3) as usize;
            for x in min_x..=max_x {
                let dx = f64::from(x) + 0.5 - center_x;
                let dy = f64::from(y) + 0.5 - center_y;
                let source_x = dx * cos + dy * sin + half_width;
                let source_y = -dx * sin + dy * cos + half_height;
                if source_x >= 0.0
                    && source_x < f64::from(source_width)
                    && source_y >= 0.0
                    && source_y < f64::from(source_height)
                {
                    let pixel = image.get_pixel(source_x.floor() as u32, source_y.floor() as u32);
                    self.blend_rgba_at_index(
                        target_index,
                        pixel[0],
                        pixel[1],
                        pixel[2],
                        pixel[3],
                        alpha,
                    );
                }
                target_index += 3;
            }
        }
    }

    fn draw_image_top_left(&mut self, image: &RgbaImage, x: f64, y: f64, alpha: u8) {
        self.draw_image_top_left_scaled_width(image, x, y, f64::from(image.width()), alpha);
    }

    fn draw_image_top_left_scaled_width(
        &mut self,
        image: &RgbaImage,
        x: f64,
        y: f64,
        target_width: f64,
        alpha: u8,
    ) {
        let source_width = image.width();
        let source_height = image.height();
        if source_width == 0 || source_height == 0 || target_width <= 0.0 {
            return;
        }
        let scale = target_width / f64::from(source_width);
        let target_height = f64::from(source_height) * scale;
        self.draw_image_top_left_scaled(image, x, y, target_width, target_height, alpha);
    }

    fn draw_image_top_left_scaled(
        &mut self,
        image: &RgbaImage,
        x: f64,
        y: f64,
        target_width: f64,
        target_height: f64,
        alpha: u8,
    ) {
        let source_width = image.width();
        let source_height = image.height();
        if source_width == 0 || source_height == 0 || target_width <= 0.0 || target_height <= 0.0 {
            return;
        }
        let left = x.floor() as i32;
        let top = y.floor() as i32;
        let width = target_width.ceil().max(1.0) as i32;
        let height = target_height.ceil().max(1.0) as i32;
        let start_x = 0.max(-left);
        let end_x = width.min(self.width as i32 - left);
        let start_y = 0.max(-top);
        let end_y = height.min(self.height as i32 - top);
        if start_x >= end_x || start_y >= end_y {
            return;
        }

        for dy in start_y..end_y {
            let source_y = (f64::from(dy) * f64::from(source_height) / target_height)
                .floor()
                .clamp(0.0, f64::from(source_height - 1)) as u32;
            let mut target_index =
                (((top + dy) as u32 * self.width + (left + start_x) as u32) * 3) as usize;
            for dx in start_x..end_x {
                let source_x = (f64::from(dx) * f64::from(source_width) / target_width)
                    .floor()
                    .clamp(0.0, f64::from(source_width - 1)) as u32;
                let pixel = image.get_pixel(source_x, source_y);
                self.blend_rgba_at_index(
                    target_index,
                    pixel[0],
                    pixel[1],
                    pixel[2],
                    pixel[3],
                    alpha,
                );
                target_index += 3;
            }
        }
    }

    fn draw_centered_image_tinted(
        &mut self,
        image: &RgbaImage,
        center_x: f64,
        center_y: f64,
        tint: Color,
        alpha: u8,
    ) {
        let source_width = image.width();
        let source_height = image.height();
        if source_width == 0 || source_height == 0 {
            return;
        }

        let left = (center_x - f64::from(source_width) / 2.0).floor() as i32;
        let top = (center_y - f64::from(source_height) / 2.0).floor() as i32;
        let start_x = 0.max(-left);
        let end_x = (source_width as i32).min(self.width as i32 - left);
        let start_y = 0.max(-top);
        let end_y = (source_height as i32).min(self.height as i32 - top);
        if start_x >= end_x || start_y >= end_y {
            return;
        }

        let source = image.as_raw();
        for y in start_y..end_y {
            let mut source_index = ((y as u32 * source_width + start_x as u32) * 4) as usize;
            let mut target_index =
                (((top + y) as u32 * self.width + (left + start_x) as u32) * 3) as usize;
            for _ in start_x..end_x {
                let r = multiply_channel(source[source_index], tint.r);
                let g = multiply_channel(source[source_index + 1], tint.g);
                let b = multiply_channel(source[source_index + 2], tint.b);
                self.blend_rgba_at_index(target_index, r, g, b, source[source_index + 3], alpha);
                source_index += 4;
                target_index += 3;
            }
        }
    }

    fn draw_centered_image_scaled(
        &mut self,
        image: &RgbaImage,
        center_x: f64,
        center_y: f64,
        scale: f64,
        alpha: u8,
    ) {
        self.draw_centered_image(
            image,
            center_x,
            center_y,
            f64::from(image.width()) * scale,
            alpha,
        );
    }

    fn draw_centered_image(
        &mut self,
        image: &RgbaImage,
        center_x: f64,
        center_y: f64,
        target_width: f64,
        alpha: u8,
    ) {
        let source_width = image.width();
        let source_height = image.height();
        if source_width == 0 || source_height == 0 || target_width <= 0.0 {
            return;
        }

        let scale = target_width / f64::from(source_width);
        let target_height = f64::from(source_height) * scale;
        let left = (center_x - target_width / 2.0).floor() as i32;
        let top = (center_y - target_height / 2.0).floor() as i32;
        let width = target_width.ceil().max(1.0) as i32;
        let height = target_height.ceil().max(1.0) as i32;
        let start_x = 0.max(-left);
        let end_x = width.min(self.width as i32 - left);
        let start_y = 0.max(-top);
        let end_y = height.min(self.height as i32 - top);
        if start_x >= end_x || start_y >= end_y {
            return;
        }

        for y in start_y..end_y {
            let source_y = (f64::from(y) / scale)
                .floor()
                .clamp(0.0, f64::from(source_height - 1)) as u32;
            let mut target_index =
                (((top + y) as u32 * self.width + (left + start_x) as u32) * 3) as usize;
            for x in start_x..end_x {
                let source_x = (f64::from(x) / scale)
                    .floor()
                    .clamp(0.0, f64::from(source_width - 1)) as u32;
                let pixel = image.get_pixel(source_x, source_y);
                self.blend_rgba_at_index(
                    target_index,
                    pixel[0],
                    pixel[1],
                    pixel[2],
                    pixel[3],
                    alpha,
                );
                target_index += 3;
            }
        }
    }

    fn blend_pixel_at_index(&mut self, index: usize, color: Color) {
        if color.a == 255 {
            self.pixels[index] = color.r;
            self.pixels[index + 1] = color.g;
            self.pixels[index + 2] = color.b;
            return;
        }
        if color.a == 0 {
            return;
        }

        self.pixels[index] = blend_channel(self.pixels[index], color.r, color.a);
        self.pixels[index + 1] = blend_channel(self.pixels[index + 1], color.g, color.a);
        self.pixels[index + 2] = blend_channel(self.pixels[index + 2], color.b, color.a);
    }

    fn blend_prepared_slider_pixels(
        &mut self,
        pixels: &[PreparedSliderPixel],
        style: SliderBodyStyle,
    ) {
        for pixel in pixels {
            self.blend_pixel_at_index(
                pixel.index,
                style.color_at_distance(f64::from(pixel.distance)),
            );
        }
    }

    fn blend_rgba_at_index(
        &mut self,
        index: usize,
        r: u8,
        g: u8,
        b: u8,
        source_alpha: u8,
        global_alpha: u8,
    ) {
        let alpha = ((u16::from(source_alpha) * u16::from(global_alpha)) / 255) as u8;
        if alpha == 255 {
            self.pixels[index] = r;
            self.pixels[index + 1] = g;
            self.pixels[index + 2] = b;
            return;
        }
        if alpha == 0 {
            return;
        }

        self.pixels[index] = blend_channel(self.pixels[index], r, alpha);
        self.pixels[index + 1] = blend_channel(self.pixels[index + 1], g, alpha);
        self.pixels[index + 2] = blend_channel(self.pixels[index + 2], b, alpha);
    }

    fn write_png(&self, output: &Path) -> Result<(), String> {
        if let Some(parent) = output
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent)
                .map_err(|error| format!("create output dir {}: {error}", parent.display()))?;
        }
        image::save_buffer_with_format(
            output,
            &self.pixels,
            self.width,
            self.height,
            ColorType::Rgb8,
            ImageFormat::Png,
        )
        .map_err(|error| format!("write png {}: {error}", output.display()))
    }
}

fn blend_channel(dst: u8, src: u8, alpha: u8) -> u8 {
    let dst = u16::from(dst);
    let src = u16::from(src);
    let alpha = u16::from(alpha);
    ((dst * (255 - alpha) + src * alpha + 127) / 255) as u8
}

fn shade_factor(shade: f64) -> u16 {
    (shade.clamp(0.0, 1.0) * 256.0).round() as u16
}

fn shade_channel(value: u8, shade: u16) -> u8 {
    ((u16::from(value) * shade + 128) >> 8).min(255) as u8
}

fn multiply_channel(value: u8, tint: u8) -> u8 {
    ((u16::from(value) * u16::from(tint) + 127) / 255) as u8
}

fn smoothstep(edge0: f64, edge1: f64, value: f64) -> f64 {
    let t = ((value - edge0) / (edge1 - edge0).max(0.001)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn sampled_canvas_checksum(canvas: &Canvas, frame_index: u32) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    if canvas.pixels.is_empty() {
        return hash;
    }

    let stride = (canvas.pixels.len() / 128).max(1);
    let mut index = frame_index as usize % stride;
    while index < canvas.pixels.len() {
        hash ^= u64::from(canvas.pixels[index]);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        index += stride;
    }
    hash
}

fn lerp(start: f64, end: f64, progress: f64) -> f64 {
    start + (end - start) * progress
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    distance_squared(a, b).sqrt()
}

fn distance_squared_to_polyline(point: (f64, f64), points: &[(f64, f64)]) -> f64 {
    let mut best = f64::INFINITY;
    for pair in points.windows(2) {
        best = best.min(distance_squared_to_segment(point, pair[0], pair[1]));
    }
    best
}

fn distance_squared_to_segment(point: (f64, f64), start: (f64, f64), end: (f64, f64)) -> f64 {
    let length_sq = distance_squared(start, end);
    if length_sq <= 0.001 {
        return distance_squared(point, start);
    }
    let t = (((point.0 - start.0) * (end.0 - start.0) + (point.1 - start.1) * (end.1 - start.1))
        / length_sq)
        .clamp(0.0, 1.0);
    let projection = (
        start.0 + (end.0 - start.0) * t,
        start.1 + (end.1 - start.1) * t,
    );
    distance_squared(point, projection)
}

fn distance_squared(a: (f64, f64), b: (f64, f64)) -> f64 {
    let dx = a.0 - b.0;
    let dy = a.1 - b.1;
    dx * dx + dy * dy
}

fn normalize_angle(angle: f64) -> f64 {
    angle.rem_euclid(std::f64::consts::TAU)
}

#[derive(Debug, Clone, Copy)]
struct Color {
    r: u8,
    g: u8,
    b: u8,
    a: u8,
}

impl Color {
    fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }
}

fn optional_path_json(value: Option<&Path>) -> String {
    value
        .map(|path| format!("\"{}\"", escape_json(&path.display().to_string())))
        .unwrap_or_else(|| "null".to_string())
}

fn escape_json(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

#[cfg(test)]
mod tests {
    use super::{
        Canvas, HIT_OBJECT_FADE_OUT_MS, HitObject, HitObjectKind, PlayfieldTransform,
        PreparedHitObjects, PreparedSkinAssets, ReplayVisualTimeline, SkinAssets,
        draw_cursor_trail, fade_in_alpha, hidden_pre_hit_alpha, hidden_slider_has_disappeared,
        object_alpha, render_preview_canvas_into, should_draw_cursor_trail,
        should_draw_cursor_trail_sample, slider_control_points, slider_object_alpha,
    };
    use crate::beatmap::{Beatmap, ComboColor, HitSample};
    use crate::osu_mods::{MOD_AUTOPLAY, MOD_HIDDEN};
    use crate::replay::ReplayMetadata;
    use crate::timeline::SampledCursor;

    #[test]
    fn maps_center_of_osu_playfield_to_center_of_image() {
        let transform = PlayfieldTransform::new(1920, 1080);
        let (x, y) = transform.map(256.0, 192.0);
        assert!((x - 960.0).abs() < 0.001);
        assert!((y - 540.0).abs() < 0.001);
    }

    #[test]
    fn object_fade_in_uses_full_fade_window() {
        assert_eq!(fade_in_alpha(0, 400), 0.0);
        assert!(fade_in_alpha(100, 400) < 0.25);
        assert!((fade_in_alpha(200, 400) - 0.5).abs() < 0.001);
        assert!(fade_in_alpha(300, 400) > 0.75);
        assert_eq!(fade_in_alpha(400, 400), 1.0);
    }

    #[test]
    fn circle_fades_out_after_hit_time() {
        let object = test_circle(1000);
        assert_eq!(object_alpha(&object, 1000, 600, 400, 0), 255);
        let middle = object_alpha(&object, 1000 + HIT_OBJECT_FADE_OUT_MS / 2, 600, 400, 0);
        assert!((120..=136).contains(&middle));
        assert_eq!(
            object_alpha(&object, 1000 + HIT_OBJECT_FADE_OUT_MS, 600, 400, 0),
            0
        );
    }

    #[test]
    fn hidden_circle_uses_same_post_hit_fade_out() {
        let object = test_circle(1000);
        assert_eq!(object_alpha(&object, 1000, 600, 400, MOD_HIDDEN), 0);
        assert_eq!(
            object_alpha(
                &object,
                1000 + HIT_OBJECT_FADE_OUT_MS / 2,
                600,
                400,
                MOD_HIDDEN
            ),
            0
        );
    }

    #[test]
    fn hidden_objects_fade_out_early_during_preempt() {
        assert_eq!(hidden_pre_hit_alpha(0, 1000), 0.0);
        assert!(hidden_pre_hit_alpha(120, 1000) > 0.75);
        assert!(hidden_pre_hit_alpha(360, 1000) < 0.75);
        assert_eq!(hidden_pre_hit_alpha(650, 1000), 0.0);
    }

    #[test]
    fn hidden_slider_is_gone_after_hit_time() {
        let object = test_slider(1000, 1800);
        assert!(!hidden_slider_has_disappeared(&object, 999, MOD_HIDDEN));
        assert!(hidden_slider_has_disappeared(&object, 1000, MOD_HIDDEN));
        assert!(hidden_slider_has_disappeared(&object, 1400, MOD_HIDDEN));
        assert_eq!(object_alpha(&object, 1000, 600, 400, MOD_HIDDEN), 0);
        assert_eq!(slider_object_alpha(&object, 1000, 255, MOD_HIDDEN), 0);
        assert_eq!(slider_object_alpha(&object, 1400, 255, MOD_HIDDEN), 0);
    }

    #[test]
    fn slider_control_points_follow_stack_offset() {
        let mut object = test_slider(1000, 1800);
        object.x = 256;
        object.y = 192;
        object.stacked_x = 250.0;
        object.stacked_y = 186.0;
        let HitObjectKind::Slider { ref mut curve, .. } = object.kind else {
            unreachable!("test object is slider");
        };
        *curve = "L|356:192".to_string();
        let curve = curve.clone();

        let points = slider_control_points(&object, &curve);
        assert_eq!(points[0], (250.0, 186.0));
        assert_eq!(points[1], (350.0, 186.0));
    }

    #[test]
    fn hidden_slider_post_hit_draws_no_pixels_even_with_cursor() {
        let beatmap = test_beatmap(vec![test_slider(1000, 1800)]);
        let replay_metadata = test_replay_metadata(MOD_HIDDEN | MOD_AUTOPLAY);
        let timeline = ReplayVisualTimeline::new(&beatmap, &replay_metadata, &[]);
        let transform = PlayfieldTransform::new(640, 360);
        let skin_assets = PreparedSkinAssets::new(&SkinAssets::default(), transform, 5.0, 640, 360);
        let prepared = PreparedHitObjects::new(&beatmap, transform, 640, 360, true);
        let base = Canvas::new(640, 360).expect("canvas");
        let replay_frames = vec![
            crate::replay::ReplayFrame {
                time_delta: 1040,
                time: 1040,
                x: 262.0,
                y: 192.0,
                keys: 1,
            },
            crate::replay::ReplayFrame {
                time_delta: 260,
                time: 1300,
                x: 286.0,
                y: 192.0,
                keys: 1,
            },
        ];
        let cursor = Some(SampledCursor {
            x: 286.0,
            y: 192.0,
            keys: 1,
        });
        let mut with_slider = base.clone();
        let mut without_slider = base.clone();

        let with_stats = render_preview_canvas_into(
            &mut with_slider,
            &base,
            false,
            &beatmap,
            &timeline,
            &[0],
            &skin_assets,
            &prepared,
            &replay_frames,
            cursor,
            None,
            1300,
            640,
            360,
        );
        let without_stats = render_preview_canvas_into(
            &mut without_slider,
            &base,
            false,
            &beatmap,
            &timeline,
            &[],
            &skin_assets,
            &prepared,
            &replay_frames,
            cursor,
            None,
            1300,
            640,
            360,
        );

        assert_eq!(with_stats.visible_object_count, 0);
        assert_eq!(with_stats.visible_slider_body_count, 0);
        assert_eq!(with_slider.pixels, without_slider.pixels);
        assert_eq!(without_stats.visible_object_count, 0);
    }

    #[test]
    fn hidden_slider_active_keeps_cursor_trail_pixels() {
        let beatmap = test_beatmap(vec![test_slider(1000, 1800)]);
        let transform = PlayfieldTransform::new(640, 360);
        let skin_assets = PreparedSkinAssets::new(&SkinAssets::default(), transform, 5.0, 640, 360);
        let base = Canvas::new(640, 360).expect("canvas");
        let mut with_trail = base.clone();

        draw_cursor_trail(
            &mut with_trail,
            transform,
            &skin_assets,
            &beatmap,
            &[],
            MOD_HIDDEN | MOD_AUTOPLAY,
            1300,
        );

        assert_ne!(with_trail.pixels, base.pixels);
    }

    #[test]
    fn hidden_cursor_trail_keeps_active_slider_samples() {
        let beatmap = test_beatmap(vec![test_slider(1000, 1800)]);

        assert!(should_draw_cursor_trail(&beatmap, 720, MOD_HIDDEN));
        assert!(should_draw_cursor_trail(&beatmap, 748, MOD_HIDDEN));
        assert!(should_draw_cursor_trail(&beatmap, 990, MOD_HIDDEN));
        assert!(should_draw_cursor_trail(&beatmap, 1000, MOD_HIDDEN));
        assert!(should_draw_cursor_trail(&beatmap, 1800, MOD_HIDDEN));
        assert!(should_draw_cursor_trail(&beatmap, 2060, MOD_HIDDEN));
        assert!(should_draw_cursor_trail(&beatmap, 2061, MOD_HIDDEN));
        assert!(should_draw_cursor_trail(&beatmap, 1400, 0));

        assert!(should_draw_cursor_trail_sample(&beatmap, 720, MOD_HIDDEN));
        assert!(should_draw_cursor_trail_sample(&beatmap, 748, MOD_HIDDEN));
        assert!(should_draw_cursor_trail_sample(&beatmap, 990, MOD_HIDDEN));
        assert!(should_draw_cursor_trail_sample(&beatmap, 1000, MOD_HIDDEN));
        assert!(should_draw_cursor_trail_sample(&beatmap, 1400, MOD_HIDDEN));
        assert!(should_draw_cursor_trail_sample(&beatmap, 1800, MOD_HIDDEN));
        assert!(should_draw_cursor_trail_sample(&beatmap, 1820, MOD_HIDDEN));
        assert!(should_draw_cursor_trail_sample(&beatmap, 1400, 0));
    }

    #[test]
    fn hidden_slider_end_judgement_draws_no_pixels() {
        let beatmap = test_beatmap(vec![test_slider(1000, 1800)]);
        let replay_metadata = test_replay_metadata(MOD_HIDDEN | MOD_AUTOPLAY);
        let timeline = ReplayVisualTimeline::new(&beatmap, &replay_metadata, &[]);
        let transform = PlayfieldTransform::new(640, 360);
        let skin_assets = PreparedSkinAssets::new(&SkinAssets::default(), transform, 5.0, 640, 360);
        let prepared = PreparedHitObjects::new(&beatmap, transform, 640, 360, true);
        let base = Canvas::new(640, 360).expect("canvas");
        let cursor = Some(SampledCursor {
            x: 356.0,
            y: 192.0,
            keys: 1,
        });
        let mut with_slider = base.clone();
        let mut without_slider = base.clone();

        render_preview_canvas_into(
            &mut with_slider,
            &base,
            false,
            &beatmap,
            &timeline,
            &[0],
            &skin_assets,
            &prepared,
            &[],
            cursor,
            None,
            1800,
            640,
            360,
        );
        render_preview_canvas_into(
            &mut without_slider,
            &base,
            false,
            &beatmap,
            &timeline,
            &[],
            &skin_assets,
            &prepared,
            &[],
            cursor,
            None,
            1800,
            640,
            360,
        );

        assert_eq!(with_slider.pixels, without_slider.pixels);
    }

    fn test_circle(time: i32) -> HitObject {
        HitObject {
            x: 256,
            y: 192,
            stacked_x: 256.0,
            stacked_y: 192.0,
            time,
            kind: HitObjectKind::Circle,
            hit_sound: 0,
            sample: HitSample::default(),
            end_time: time,
            new_combo: false,
            combo_index: 0,
            combo_number: 1,
        }
    }

    fn test_slider(time: i32, end_time: i32) -> HitObject {
        HitObject {
            x: 256,
            y: 192,
            stacked_x: 256.0,
            stacked_y: 192.0,
            time,
            kind: HitObjectKind::Slider {
                curve: "L|356:192".to_string(),
                repeat_count: 1,
                pixel_length: 100.0,
            },
            hit_sound: 0,
            sample: HitSample::default(),
            end_time,
            new_combo: false,
            combo_index: 0,
            combo_number: 1,
        }
    }

    fn test_beatmap(hit_objects: Vec<HitObject>) -> Beatmap {
        Beatmap {
            audio_filename: None,
            background_filename: None,
            stack_leniency: 0.7,
            title: "test".to_string(),
            artist: "test".to_string(),
            creator: "test".to_string(),
            version: "test".to_string(),
            beatmap_id: None,
            beatmap_set_id: None,
            hp_drain_rate: 5.0,
            circle_size: 5.0,
            overall_difficulty: 5.0,
            approach_rate: 9.0,
            slider_multiplier: 1.4,
            slider_tick_rate: 1.0,
            combo_colors: vec![ComboColor {
                r: 255,
                g: 192,
                b: 0,
            }],
            timing_points: Vec::new(),
            hit_objects,
        }
    }

    fn test_replay_metadata(mods: i32) -> ReplayMetadata {
        ReplayMetadata {
            game_mode: 0,
            game_version: 0,
            beatmap_md5: String::new(),
            player_name: "auto-play".to_string(),
            replay_md5: String::new(),
            count_300: 1,
            count_100: 0,
            count_50: 0,
            count_geki: 0,
            count_katu: 0,
            count_miss: 0,
            score: 300,
            max_combo: 1,
            perfect: true,
            mods,
            life_bar_graph: String::new(),
            timestamp: 0,
            replay_data_length: 0,
            replay_data: Vec::new(),
        }
    }
}
