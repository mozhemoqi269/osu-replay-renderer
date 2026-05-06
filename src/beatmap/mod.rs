use std::fs;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct Beatmap {
    pub audio_filename: Option<String>,
    pub background_filename: Option<String>,
    pub stack_leniency: f64,
    pub title: String,
    pub artist: String,
    pub creator: String,
    pub version: String,
    pub beatmap_id: Option<i32>,
    pub beatmap_set_id: Option<i32>,
    pub hp_drain_rate: f64,
    pub circle_size: f64,
    pub overall_difficulty: f64,
    pub approach_rate: f64,
    pub slider_multiplier: f64,
    pub slider_tick_rate: f64,
    pub combo_colors: Vec<ComboColor>,
    pub timing_points: Vec<TimingPoint>,
    pub hit_objects: Vec<HitObject>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComboColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct TimingPoint {
    pub time: f64,
    pub beat_length: f64,
    pub meter: i32,
    pub sample_set: i32,
    pub sample_index: i32,
    pub volume: i32,
    pub uninherited: bool,
    pub effects: i32,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct HitObject {
    pub x: i32,
    pub y: i32,
    pub stacked_x: f64,
    pub stacked_y: f64,
    pub time: i32,
    pub kind: HitObjectKind,
    pub hit_sound: i32,
    pub sample: HitSample,
    pub end_time: i32,
    pub new_combo: bool,
    pub combo_index: usize,
    pub combo_number: u32,
}

#[derive(Debug, Clone, Default)]
#[allow(dead_code)]
pub struct HitSample {
    pub normal_set: i32,
    pub addition_set: i32,
    pub index: i32,
    pub volume: i32,
    pub filename: Option<String>,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum HitObjectKind {
    Circle,
    Slider {
        curve: String,
        repeat_count: i32,
        pixel_length: f64,
    },
    Spinner,
    Hold,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    None,
    General,
    Metadata,
    Difficulty,
    Colours,
    Events,
    TimingPoints,
    HitObjects,
    Other,
}

pub fn parse_beatmap(path: &Path) -> Result<Beatmap, String> {
    let content = fs::read_to_string(path)
        .map_err(|error| format!("read beatmap {}: {error}", path.display()))?;
    parse_beatmap_str(&content)
}

pub fn parse_beatmap_str(content: &str) -> Result<Beatmap, String> {
    let mut builder = BeatmapBuilder::default();
    let mut section = Section::None;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }

        if line.starts_with('[') && line.ends_with(']') {
            section = match &line[1..line.len() - 1] {
                "General" => Section::General,
                "Metadata" => Section::Metadata,
                "Difficulty" => Section::Difficulty,
                "Colours" => Section::Colours,
                "Events" => Section::Events,
                "TimingPoints" => Section::TimingPoints,
                "HitObjects" => Section::HitObjects,
                _ => Section::Other,
            };
            continue;
        }

        match section {
            Section::General => parse_key_value(line, |key, value| {
                if key == "AudioFilename" {
                    builder.audio_filename = Some(value.to_string());
                } else if key == "StackLeniency" {
                    builder.stack_leniency = parse_f64(value, builder.stack_leniency);
                }
            }),
            Section::Metadata => parse_key_value(line, |key, value| match key {
                "Title" => builder.title = value.to_string(),
                "Artist" => builder.artist = value.to_string(),
                "Creator" => builder.creator = value.to_string(),
                "Version" => builder.version = value.to_string(),
                "BeatmapID" => builder.beatmap_id = value.parse::<i32>().ok(),
                "BeatmapSetID" => builder.beatmap_set_id = value.parse::<i32>().ok(),
                _ => {}
            }),
            Section::Difficulty => parse_key_value(line, |key, value| match key {
                "HPDrainRate" => builder.hp_drain_rate = parse_f64(value, builder.hp_drain_rate),
                "CircleSize" => builder.circle_size = parse_f64(value, builder.circle_size),
                "OverallDifficulty" => {
                    builder.overall_difficulty = parse_f64(value, builder.overall_difficulty);
                }
                "ApproachRate" => builder.approach_rate = parse_f64(value, builder.approach_rate),
                "SliderMultiplier" => {
                    builder.slider_multiplier = parse_f64(value, builder.slider_multiplier);
                }
                "SliderTickRate" => {
                    builder.slider_tick_rate = parse_f64(value, builder.slider_tick_rate);
                }
                _ => {}
            }),
            Section::Colours => parse_key_value(line, |key, value| {
                if key.starts_with("Combo") {
                    if let Some(color) = parse_combo_color(value) {
                        builder.combo_colors.push(color);
                    }
                }
            }),
            Section::Events => {
                if builder.background_filename.is_none() {
                    builder.background_filename = parse_background_event(line);
                }
            }
            Section::TimingPoints => {
                if let Some(timing_point) = parse_timing_point(line)? {
                    builder.timing_points.push(timing_point);
                }
            }
            Section::HitObjects => {
                if let Some(hit_object) = parse_hit_object(line)? {
                    builder.hit_objects.push(hit_object);
                }
            }
            Section::None | Section::Other => {}
        }
    }

    builder
        .timing_points
        .sort_by(|a, b| a.time.total_cmp(&b.time));
    builder.hit_objects.sort_by_key(|object| object.time);
    apply_slider_end_times(
        &mut builder.hit_objects,
        &builder.timing_points,
        builder.slider_multiplier,
    );
    apply_combo_metadata(&mut builder.hit_objects);
    apply_stacking(
        &mut builder.hit_objects,
        builder.stack_leniency,
        builder.circle_size,
        builder.approach_rate,
    );
    Ok(builder.build())
}

fn parse_key_value(line: &str, mut visit: impl FnMut(&str, &str)) {
    if let Some((key, value)) = line.split_once(':') {
        visit(key.trim(), value.trim());
    }
}

fn parse_timing_point(line: &str) -> Result<Option<TimingPoint>, String> {
    let fields: Vec<&str> = line.split(',').map(str::trim).collect();
    if fields.len() < 2 {
        return Ok(None);
    }

    Ok(Some(TimingPoint {
        time: parse_required_f64(fields[0], "timing point time")?,
        beat_length: parse_required_f64(fields[1], "timing point beat length")?,
        meter: parse_i32_field(fields.get(2).copied(), 4),
        sample_set: parse_i32_field(fields.get(3).copied(), 0),
        sample_index: parse_i32_field(fields.get(4).copied(), 0),
        volume: parse_i32_field(fields.get(5).copied(), 100),
        uninherited: parse_i32_field(fields.get(6).copied(), 1) == 1,
        effects: parse_i32_field(fields.get(7).copied(), 0),
    }))
}

fn parse_hit_object(line: &str) -> Result<Option<HitObject>, String> {
    let fields: Vec<&str> = line.split(',').map(str::trim).collect();
    if fields.len() < 5 {
        return Ok(None);
    }

    let object_type = parse_required_i32(fields[3], "hit object type")?;
    let time = parse_required_i32(fields[2], "hit object time")?;
    let kind = if object_type & 2 != 0 {
        HitObjectKind::Slider {
            curve: fields.get(5).copied().unwrap_or("").to_string(),
            repeat_count: parse_i32_field(fields.get(6).copied(), 1),
            pixel_length: parse_f64_field(fields.get(7), 0.0),
        }
    } else if object_type & 8 != 0 {
        HitObjectKind::Spinner
    } else if object_type & 128 != 0 {
        HitObjectKind::Hold
    } else if object_type & 1 != 0 {
        HitObjectKind::Circle
    } else {
        HitObjectKind::Unknown
    };

    let end_time = match kind {
        HitObjectKind::Spinner | HitObjectKind::Hold => {
            parse_i32_field(fields.get(5).copied(), time)
        }
        HitObjectKind::Circle | HitObjectKind::Slider { .. } | HitObjectKind::Unknown => time,
    };

    Ok(Some(HitObject {
        x: parse_required_i32(fields[0], "hit object x")?,
        y: parse_required_i32(fields[1], "hit object y")?,
        stacked_x: parse_required_i32(fields[0], "hit object x")? as f64,
        stacked_y: parse_required_i32(fields[1], "hit object y")? as f64,
        time,
        kind,
        hit_sound: parse_required_i32(fields[4], "hit object hit sound")?,
        sample: parse_hit_sample(fields.last().copied().unwrap_or("")),
        end_time,
        new_combo: object_type & 4 != 0,
        combo_index: 0,
        combo_number: 1,
    }))
}

fn parse_hit_sample(value: &str) -> HitSample {
    if value.is_empty() || !value.contains(':') {
        return HitSample::default();
    }
    let fields: Vec<&str> = value.split(':').collect();
    HitSample {
        normal_set: parse_i32_field(fields.first().copied(), 0),
        addition_set: parse_i32_field(fields.get(1).copied(), 0),
        index: parse_i32_field(fields.get(2).copied(), 0),
        volume: parse_i32_field(fields.get(3).copied(), 0),
        filename: fields
            .get(4)
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
            .map(ToString::to_string),
    }
}

fn apply_combo_metadata(hit_objects: &mut [HitObject]) {
    let mut combo_index = 0_usize;
    let mut combo_number = 0_u32;
    for object in hit_objects {
        if object.new_combo || combo_number == 0 {
            if combo_number != 0 {
                combo_index += 1;
            }
            combo_number = 1;
        } else {
            combo_number += 1;
        }
        object.combo_index = combo_index;
        object.combo_number = combo_number;
    }
}

fn apply_stacking(
    hit_objects: &mut [HitObject],
    stack_leniency: f64,
    circle_size: f64,
    approach_rate: f64,
) {
    if hit_objects.len() <= 1 {
        return;
    }

    let stack_threshold =
        (approach_preempt_ms(approach_rate) as f64 * stack_leniency.clamp(0.0, 1.0)) as i32;
    let stack_distance = 3.0_f64;
    let stack_offset = stack_offset(circle_size);
    let mut stack_heights = vec![0_i32; hit_objects.len()];

    for index in (0..hit_objects.len()).rev() {
        let object_time = hit_objects[index].time;
        for next_index in (index + 1)..hit_objects.len() {
            if hit_objects[next_index].time - object_time > stack_threshold {
                break;
            }
            if object_distance(&hit_objects[index], &hit_objects[next_index]) <= stack_distance {
                stack_heights[index] = stack_heights[next_index] + 1;
                break;
            }
        }
    }

    for (index, object) in hit_objects.iter_mut().enumerate() {
        let offset = f64::from(stack_heights[index]) * stack_offset;
        object.stacked_x = f64::from(object.x) - offset;
        object.stacked_y = f64::from(object.y) - offset;
    }
}

fn object_distance(a: &HitObject, b: &HitObject) -> f64 {
    let dx = f64::from(a.x - b.x);
    let dy = f64::from(a.y - b.y);
    (dx * dx + dy * dy).sqrt()
}

fn stack_offset(circle_size: f64) -> f64 {
    let scale = osu_circle_radius(circle_size) / 64.0;
    (6.4 * scale).clamp(3.0, 9.0)
}

fn approach_preempt_ms(approach_rate: f64) -> i32 {
    let ar = approach_rate.clamp(0.0, 10.0);
    if ar < 5.0 {
        (1800.0 - 120.0 * ar).round() as i32
    } else {
        (1200.0 - 150.0 * (ar - 5.0)).round() as i32
    }
}

fn osu_circle_radius(circle_size: f64) -> f64 {
    (54.4 - 4.48 * circle_size).max(8.0)
}

fn apply_slider_end_times(
    hit_objects: &mut [HitObject],
    timing_points: &[TimingPoint],
    slider_multiplier: f64,
) {
    for hit_object in hit_objects {
        let HitObjectKind::Slider {
            repeat_count,
            pixel_length,
            ..
        } = hit_object.kind
        else {
            continue;
        };

        let timing = timing_at(timing_points, hit_object.time);
        let slider_velocity = timing.slider_velocity.max(0.1);
        let beat_length = timing.beat_length.max(1.0);
        let duration = pixel_length * f64::from(repeat_count.max(1)) * beat_length
            / (slider_multiplier.max(0.1) * 100.0 * slider_velocity);
        hit_object.end_time = hit_object.time + duration.round() as i32;
    }
}

fn timing_at(timing_points: &[TimingPoint], time: i32) -> ActiveTiming {
    let mut beat_length = 500.0;
    let mut slider_velocity = 1.0;

    for point in timing_points {
        if point.time > f64::from(time) {
            break;
        }

        if point.uninherited {
            beat_length = point.beat_length;
        } else if point.beat_length < 0.0 {
            slider_velocity = (-100.0 / point.beat_length).clamp(0.1, 10.0);
        }
    }

    ActiveTiming {
        beat_length,
        slider_velocity,
    }
}

fn parse_background_event(line: &str) -> Option<String> {
    let fields = parse_csv_line(line);
    if fields.first().map(String::as_str) != Some("0") {
        return None;
    }

    fields.get(2).filter(|value| !value.is_empty()).cloned()
}

fn parse_csv_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;

    for ch in line.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => {
                fields.push(current.trim().to_string());
                current.clear();
            }
            _ => current.push(ch),
        }
    }

    fields.push(current.trim().to_string());
    fields
}

fn parse_required_i32(value: &str, label: &str) -> Result<i32, String> {
    value
        .parse::<i32>()
        .map_err(|error| format!("invalid {label}: {value}: {error}"))
}

fn parse_required_f64(value: &str, label: &str) -> Result<f64, String> {
    value
        .parse::<f64>()
        .map_err(|error| format!("invalid {label}: {value}: {error}"))
}

fn parse_i32_field(value: Option<&str>, fallback: i32) -> i32 {
    value
        .and_then(|value| value.parse::<i32>().ok())
        .unwrap_or(fallback)
}

fn parse_f64_field(value: Option<&&str>, fallback: f64) -> f64 {
    value
        .and_then(|value| value.parse::<f64>().ok())
        .unwrap_or(fallback)
}

fn parse_f64(value: &str, fallback: f64) -> f64 {
    value.parse::<f64>().unwrap_or(fallback)
}

fn parse_combo_color(value: &str) -> Option<ComboColor> {
    let mut parts = value.split(',').map(str::trim);
    let r = parts.next()?.parse::<u8>().ok()?;
    let g = parts.next()?.parse::<u8>().ok()?;
    let b = parts.next()?.parse::<u8>().ok()?;
    Some(ComboColor { r, g, b })
}

#[derive(Debug, Clone, Copy)]
struct ActiveTiming {
    beat_length: f64,
    slider_velocity: f64,
}

#[derive(Debug, Clone)]
struct BeatmapBuilder {
    audio_filename: Option<String>,
    background_filename: Option<String>,
    stack_leniency: f64,
    title: String,
    artist: String,
    creator: String,
    version: String,
    beatmap_id: Option<i32>,
    beatmap_set_id: Option<i32>,
    hp_drain_rate: f64,
    circle_size: f64,
    overall_difficulty: f64,
    approach_rate: f64,
    slider_multiplier: f64,
    slider_tick_rate: f64,
    combo_colors: Vec<ComboColor>,
    timing_points: Vec<TimingPoint>,
    hit_objects: Vec<HitObject>,
}

impl Default for BeatmapBuilder {
    fn default() -> Self {
        Self {
            audio_filename: None,
            background_filename: None,
            stack_leniency: 0.7,
            title: String::new(),
            artist: String::new(),
            creator: String::new(),
            version: String::new(),
            beatmap_id: None,
            beatmap_set_id: None,
            hp_drain_rate: 5.0,
            circle_size: 5.0,
            overall_difficulty: 5.0,
            approach_rate: 5.0,
            slider_multiplier: 1.4,
            slider_tick_rate: 1.0,
            combo_colors: Vec::new(),
            timing_points: Vec::new(),
            hit_objects: Vec::new(),
        }
    }
}

impl BeatmapBuilder {
    fn build(self) -> Beatmap {
        Beatmap {
            audio_filename: self.audio_filename,
            background_filename: self.background_filename,
            stack_leniency: self.stack_leniency,
            title: self.title,
            artist: self.artist,
            creator: self.creator,
            version: self.version,
            beatmap_id: self.beatmap_id,
            beatmap_set_id: self.beatmap_set_id,
            hp_drain_rate: self.hp_drain_rate,
            circle_size: self.circle_size,
            overall_difficulty: self.overall_difficulty,
            approach_rate: self.approach_rate,
            slider_multiplier: self.slider_multiplier,
            slider_tick_rate: self.slider_tick_rate,
            combo_colors: if self.combo_colors.is_empty() {
                default_combo_colors()
            } else {
                self.combo_colors
            },
            timing_points: self.timing_points,
            hit_objects: self.hit_objects,
        }
    }
}

fn default_combo_colors() -> Vec<ComboColor> {
    vec![
        ComboColor {
            r: 255,
            g: 192,
            b: 0,
        },
        ComboColor { r: 0, g: 202, b: 0 },
        ComboColor {
            r: 18,
            g: 124,
            b: 255,
        },
        ComboColor {
            r: 242,
            g: 24,
            b: 57,
        },
    ]
}

impl Beatmap {
    pub fn last_object_end_time(&self) -> Option<i32> {
        self.hit_objects.iter().map(|object| object.end_time).max()
    }

    pub fn object_kind_counts(&self) -> HitObjectKindCounts {
        let mut counts = HitObjectKindCounts::default();
        for object in &self.hit_objects {
            match object.kind {
                HitObjectKind::Circle => counts.circles += 1,
                HitObjectKind::Slider { .. } => counts.sliders += 1,
                HitObjectKind::Spinner => counts.spinners += 1,
                HitObjectKind::Hold => counts.holds += 1,
                HitObjectKind::Unknown => counts.unknown += 1,
            }
        }
        counts
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct HitObjectKindCounts {
    pub circles: usize,
    pub sliders: usize,
    pub spinners: usize,
    pub holds: usize,
    pub unknown: usize,
}

#[cfg(test)]
mod tests {
    use super::parse_beatmap_str;

    #[test]
    fn parses_basic_beatmap_fields() {
        let beatmap = parse_beatmap_str(
            r#"osu file format v14

[General]
AudioFilename: audio.ogg

[Metadata]
Title:Song
Artist:Artist
Creator:Mapper
Version:Hard
BeatmapID:1
BeatmapSetID:2

[Difficulty]
CircleSize:4
ApproachRate:9
SliderMultiplier:1.4

[Colours]
Combo1 : 252,133,133
Combo2 : 217,142,244

[Events]
0,0,"bg.jpg",0,0

[TimingPoints]
0,500,4,2,1,80,1,0

[HitObjects]
256,192,1000,1,0,0:0:0:0:
128,128,1500,2,0,L|256:128,2,140
"#,
        )
        .expect("beatmap should parse");

        assert_eq!(beatmap.audio_filename.as_deref(), Some("audio.ogg"));
        assert_eq!(beatmap.background_filename.as_deref(), Some("bg.jpg"));
        assert_eq!(beatmap.title, "Song");
        assert_eq!(beatmap.combo_colors.len(), 2);
        assert_eq!(beatmap.combo_colors[0].r, 252);
        assert_eq!(beatmap.hit_objects.len(), 2);
        assert_eq!(beatmap.hit_objects[0].combo_number, 1);
        assert_eq!(beatmap.hit_objects[1].combo_number, 2);
        assert!(
            beatmap
                .last_object_end_time()
                .is_some_and(|time| time > 1500)
        );
    }
}
