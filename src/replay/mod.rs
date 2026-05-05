use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;

#[derive(Debug, Clone)]
pub struct ReplayMetadata {
    pub game_mode: u8,
    pub game_version: i32,
    pub beatmap_md5: String,
    pub player_name: String,
    pub replay_md5: String,
    pub count_300: u16,
    pub count_100: u16,
    pub count_50: u16,
    pub count_geki: u16,
    pub count_katu: u16,
    pub count_miss: u16,
    pub score: i32,
    pub max_combo: u16,
    pub perfect: bool,
    pub mods: i32,
    pub life_bar_graph: String,
    pub timestamp: i64,
    pub replay_data_length: i32,
    pub replay_data: Vec<u8>,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct ReplayFrame {
    pub time_delta: i32,
    pub time: i32,
    pub x: f64,
    pub y: f64,
    pub keys: i32,
}

pub fn parse_replay_metadata(path: &Path) -> Result<ReplayMetadata, String> {
    let bytes =
        fs::read(path).map_err(|error| format!("read replay {}: {error}", path.display()))?;
    let mut reader = ReplayReader::new(&bytes);

    let mut metadata = ReplayMetadata {
        game_mode: reader.read_u8()?,
        game_version: reader.read_i32()?,
        beatmap_md5: reader.read_osu_string()?,
        player_name: reader.read_osu_string()?,
        replay_md5: reader.read_osu_string()?,
        count_300: reader.read_u16()?,
        count_100: reader.read_u16()?,
        count_50: reader.read_u16()?,
        count_geki: reader.read_u16()?,
        count_katu: reader.read_u16()?,
        count_miss: reader.read_u16()?,
        score: reader.read_i32()?,
        max_combo: reader.read_u16()?,
        perfect: reader.read_u8()? != 0,
        mods: reader.read_i32()?,
        life_bar_graph: reader.read_osu_string()?,
        timestamp: reader.read_i64()?,
        replay_data_length: reader.read_i32()?,
        replay_data: Vec::new(),
    };

    if metadata.replay_data_length < 0 {
        return Err(format!(
            "invalid replay data length: {}",
            metadata.replay_data_length
        ));
    }
    metadata.replay_data = reader
        .read_exact(metadata.replay_data_length as usize)?
        .to_vec();

    if metadata.game_mode != 0 {
        return Err(format!(
            "only osu!standard replays are supported now, got mode {}",
            metadata.game_mode
        ));
    }

    Ok(metadata)
}

pub fn parse_replay_frames(metadata: &ReplayMetadata) -> Result<Vec<ReplayFrame>, String> {
    let decoded = decompress_lzma(&metadata.replay_data)?;
    let text = String::from_utf8(decoded)
        .map_err(|error| format!("invalid replay frame utf8: {error}"))?;
    parse_replay_frames_str(&text)
}

pub fn parse_replay_frames_str(text: &str) -> Result<Vec<ReplayFrame>, String> {
    let mut frames = Vec::new();
    let mut absolute_time = 0_i32;

    for raw_frame in text.split(',') {
        let frame = raw_frame.trim();
        if frame.is_empty() {
            continue;
        }

        let fields: Vec<&str> = frame.split('|').collect();
        if fields.len() < 4 {
            continue;
        }

        let time_delta = match fields[0].parse::<i32>() {
            Ok(value) => value,
            Err(_) => continue,
        };

        if time_delta == -12345 {
            continue;
        }

        absolute_time = absolute_time.saturating_add(time_delta);
        frames.push(ReplayFrame {
            time_delta,
            time: absolute_time,
            x: fields[1]
                .parse::<f64>()
                .map_err(|error| format!("invalid replay frame x '{}': {error}", fields[1]))?,
            y: fields[2]
                .parse::<f64>()
                .map_err(|error| format!("invalid replay frame y '{}': {error}", fields[2]))?,
            keys: fields[3]
                .parse::<i32>()
                .map_err(|error| format!("invalid replay frame keys '{}': {error}", fields[3]))?,
        });
    }

    Ok(frames)
}

fn decompress_lzma(input: &[u8]) -> Result<Vec<u8>, String> {
    let mut child = Command::new("xz")
        .arg("-dc")
        .arg("--format=lzma")
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("failed to spawn xz for replay LZMA decode: {error}"))?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "failed to open xz stdin".to_string())?;
    let input = input.to_vec();
    let writer = thread::spawn(move || {
        stdin
            .write_all(&input)
            .map_err(|error| format!("failed to write replay data to xz: {error}"))
    });

    let output = child
        .wait_with_output()
        .map_err(|error| format!("failed to wait for xz: {error}"))?;
    writer
        .join()
        .map_err(|_| "xz stdin writer thread panicked".to_string())??;

    if !output.status.success() {
        return Err(format!(
            "xz failed to decode replay LZMA data: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }

    Ok(output.stdout)
}

struct ReplayReader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

#[cfg(test)]
mod tests {
    use super::parse_replay_frames_str;

    #[test]
    fn parses_replay_frame_stream() {
        let frames = parse_replay_frames_str("0|256|192|0,16|260.5|193.25|5,-12345|0|0|0,")
            .expect("frames should parse");

        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].time, 0);
        assert_eq!(frames[1].time, 16);
        assert_eq!(frames[1].keys, 5);
    }
}

impl<'a> ReplayReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    fn read_u8(&mut self) -> Result<u8, String> {
        let bytes = self.read_exact(1)?;
        Ok(bytes[0])
    }

    fn read_u16(&mut self) -> Result<u16, String> {
        let bytes = self.read_exact(2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn read_i32(&mut self) -> Result<i32, String> {
        let bytes = self.read_exact(4)?;
        Ok(i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn read_i64(&mut self) -> Result<i64, String> {
        let bytes = self.read_exact(8)?;
        Ok(i64::from_le_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]))
    }

    fn read_osu_string(&mut self) -> Result<String, String> {
        let marker = self.read_u8()?;
        match marker {
            0x00 => Ok(String::new()),
            0x0b => {
                let length = self.read_uleb128()? as usize;
                let bytes = self.read_exact(length)?;
                String::from_utf8(bytes.to_vec())
                    .map_err(|error| format!("invalid utf8 string: {error}"))
            }
            _ => Err(format!("invalid osu string marker: 0x{marker:02x}")),
        }
    }

    fn read_uleb128(&mut self) -> Result<u64, String> {
        let mut result = 0_u64;
        let mut shift = 0_u32;

        loop {
            let byte = self.read_u8()?;
            result |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(result);
            }

            shift += 7;
            if shift >= 64 {
                return Err("uleb128 value is too large".to_string());
            }
        }
    }

    fn read_exact(&mut self, length: usize) -> Result<&'a [u8], String> {
        let end = self
            .offset
            .checked_add(length)
            .ok_or_else(|| "replay offset overflow".to_string())?;
        if end > self.bytes.len() {
            return Err("unexpected end of replay file".to_string());
        }

        let output = &self.bytes[self.offset..end];
        self.offset = end;
        Ok(output)
    }
}
