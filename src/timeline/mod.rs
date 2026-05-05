use crate::replay::ReplayFrame;

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct SampledFrame {
    pub frame_index: u32,
    pub time: i32,
    pub x: f64,
    pub y: f64,
    pub keys: i32,
}

#[derive(Debug, Clone)]
pub struct TimelineSummary {
    pub frame_count: u32,
    pub start_time: i32,
    pub end_time: i32,
    pub first_cursor: Option<(f64, f64)>,
    pub last_cursor: Option<(f64, f64)>,
}

pub fn summarize_sampled_timeline(
    replay_frames: &[ReplayFrame],
    start_time: i32,
    end_time: i32,
    fps: u32,
) -> TimelineSummary {
    let frame_count = target_frame_count(start_time, end_time, fps);
    let first = sample_cursor_at(replay_frames, start_time);
    let last = if frame_count == 0 {
        None
    } else {
        sample_cursor_at(
            replay_frames,
            start_time + frame_time_ms(frame_count - 1, fps),
        )
    };

    TimelineSummary {
        frame_count,
        start_time,
        end_time,
        first_cursor: first.map(|sample| (sample.x, sample.y)),
        last_cursor: last.map(|sample| (sample.x, sample.y)),
    }
}

#[allow(dead_code)]
pub fn sample_frame_at_index(
    replay_frames: &[ReplayFrame],
    frame_index: u32,
    start_time: i32,
    fps: u32,
) -> Option<SampledFrame> {
    let time = start_time + frame_time_ms(frame_index, fps);
    let cursor = sample_cursor_at(replay_frames, time)?;
    Some(SampledFrame {
        frame_index,
        time,
        x: cursor.x,
        y: cursor.y,
        keys: cursor.keys,
    })
}

pub fn sample_cursor_at(replay_frames: &[ReplayFrame], time: i32) -> Option<SampledCursor> {
    if replay_frames.is_empty() {
        return None;
    }

    let partition = replay_frames.partition_point(|frame| frame.time <= time);
    if partition == 0 {
        let frame = &replay_frames[0];
        return Some(SampledCursor {
            x: frame.x,
            y: frame.y,
            keys: frame.keys,
        });
    }

    if partition >= replay_frames.len() {
        let frame = replay_frames.last()?;
        return Some(SampledCursor {
            x: frame.x,
            y: frame.y,
            keys: frame.keys,
        });
    }

    let before = &replay_frames[partition - 1];
    let after = &replay_frames[partition];
    let span = after.time - before.time;
    let progress = if span <= 0 {
        0.0
    } else {
        f64::from(time - before.time) / f64::from(span)
    }
    .clamp(0.0, 1.0);

    Some(SampledCursor {
        x: lerp(before.x, after.x, progress),
        y: lerp(before.y, after.y, progress),
        keys: before.keys,
    })
}

pub fn target_frame_count(start_time: i32, end_time: i32, fps: u32) -> u32 {
    if fps == 0 || end_time <= start_time {
        return 0;
    }

    let duration_ms = u32::try_from(end_time - start_time).unwrap_or(0);
    ((u64::from(duration_ms) * u64::from(fps)).div_ceil(1000)) as u32
}

fn frame_time_ms(frame_index: u32, fps: u32) -> i32 {
    if fps == 0 {
        return 0;
    }

    ((u64::from(frame_index) * 1000) / u64::from(fps)) as i32
}

fn lerp(start: f64, end: f64, progress: f64) -> f64 {
    start + (end - start) * progress
}

#[derive(Debug, Clone, Copy)]
pub struct SampledCursor {
    pub x: f64,
    pub y: f64,
    pub keys: i32,
}

#[cfg(test)]
mod tests {
    use crate::replay::ReplayFrame;

    use super::{sample_cursor_at, target_frame_count};

    #[test]
    fn calculates_target_frame_count() {
        assert_eq!(target_frame_count(0, 1000, 60), 60);
        assert_eq!(target_frame_count(0, 1001, 60), 61);
    }

    #[test]
    fn interpolates_cursor_position() {
        let frames = vec![
            ReplayFrame {
                time_delta: 0,
                time: 0,
                x: 0.0,
                y: 10.0,
                keys: 1,
            },
            ReplayFrame {
                time_delta: 100,
                time: 100,
                x: 100.0,
                y: 30.0,
                keys: 2,
            },
        ];

        let sample = sample_cursor_at(&frames, 50).expect("sample should exist");
        assert_eq!(sample.x, 50.0);
        assert_eq!(sample.y, 20.0);
        assert_eq!(sample.keys, 1);
    }
}
