pub const MOD_NO_FAIL: i32 = 1 << 0;
pub const MOD_EASY: i32 = 1 << 1;
pub const MOD_TOUCH_DEVICE: i32 = 1 << 2;
pub const MOD_HIDDEN: i32 = 1 << 3;
pub const MOD_HARD_ROCK: i32 = 1 << 4;
pub const MOD_SUDDEN_DEATH: i32 = 1 << 5;
pub const MOD_DOUBLE_TIME: i32 = 1 << 6;
pub const MOD_RELAX: i32 = 1 << 7;
pub const MOD_HALF_TIME: i32 = 1 << 8;
pub const MOD_NIGHTCORE: i32 = 1 << 9;
pub const MOD_FLASHLIGHT: i32 = 1 << 10;
pub const MOD_AUTOPLAY: i32 = 1 << 11;
pub const MOD_SPUN_OUT: i32 = 1 << 12;
pub const MOD_AUTOPILOT: i32 = 1 << 13;
pub const MOD_PERFECT: i32 = 1 << 14;
pub const MOD_SCORE_V2: i32 = 1 << 29;

pub fn clock_rate_from_mods(mods: i32) -> f64 {
    if mods & (MOD_NIGHTCORE | MOD_DOUBLE_TIME) != 0 {
        1.5
    } else if mods & MOD_HALF_TIME != 0 {
        0.75
    } else {
        1.0
    }
}

pub fn display_mods(mods: i32) -> i32 {
    let mut display = mods;
    if has_nightcore(mods) {
        display &= !MOD_DOUBLE_TIME;
    }
    if has_perfect(mods) {
        display &= !MOD_SUDDEN_DEATH;
    }
    display
}

pub fn parse_mods(value: &str) -> Result<i32, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(0);
    }
    if let Ok(mask) = trimmed.parse::<i32>() {
        return Ok(mask);
    }

    let normalized = trimmed.to_ascii_uppercase().replace('-', "");
    if is_no_mod_token(&normalized) {
        return Ok(0);
    }

    let has_separator = normalized
        .chars()
        .any(|ch| ch == ',' || ch == '+' || ch == ';' || ch.is_ascii_whitespace());
    if has_separator {
        let mut mods = 0;
        for token in normalized
            .split(|ch: char| ch == ',' || ch == '+' || ch == ';' || ch.is_ascii_whitespace())
            .filter(|token| !token.is_empty())
        {
            if is_no_mod_token(token) {
                continue;
            }
            mods |= parse_concatenated_mods(token).map_err(|_| format!("unknown mod: {token}"))?;
        }
        return Ok(mods);
    }

    parse_concatenated_mods(&normalized)
}

fn parse_concatenated_mods(value: &str) -> Result<i32, String> {
    if let Some(bit) = mod_token_bit(value) {
        return Ok(bit);
    }

    let tokens = mod_aliases();
    let mut mods = 0;
    let mut index = 0;
    while index < value.len() {
        let Some((alias, bit)) = tokens
            .iter()
            .find(|(alias, _)| value[index..].starts_with(*alias))
        else {
            return Err(format!("unknown mod sequence near: {}", &value[index..]));
        };
        mods |= *bit;
        index += alias.len();
    }
    Ok(mods)
}

fn is_no_mod_token(value: &str) -> bool {
    matches!(value, "NM" | "NONE" | "NOMOD" | "NO MOD" | "NO MODS")
}

fn mod_token_bit(value: &str) -> Option<i32> {
    mod_aliases()
        .into_iter()
        .find(|(alias, _)| *alias == value)
        .map(|(_, bit)| bit)
}

fn mod_aliases() -> Vec<(&'static str, i32)> {
    let mut aliases = vec![
        ("NOFAIL", MOD_NO_FAIL),
        ("EASY", MOD_EASY),
        ("TOUCHDEVICE", MOD_TOUCH_DEVICE),
        ("HIDDEN", MOD_HIDDEN),
        ("HARDROCK", MOD_HARD_ROCK),
        ("SUDDENDEATH", MOD_SUDDEN_DEATH),
        ("DOUBLETIME", MOD_DOUBLE_TIME),
        ("RELAX", MOD_RELAX),
        ("HALFTIME", MOD_HALF_TIME),
        ("NIGHTCORE", MOD_NIGHTCORE),
        ("FLASHLIGHT", MOD_FLASHLIGHT),
        ("AUTOPLAY", MOD_AUTOPLAY),
        ("AUTO", MOD_AUTOPLAY),
        ("SPUNOUT", MOD_SPUN_OUT),
        ("AUTOPILOT", MOD_AUTOPILOT),
        ("PERFECT", MOD_PERFECT),
        ("SCOREV2", MOD_SCORE_V2),
        ("NF", MOD_NO_FAIL),
        ("EZ", MOD_EASY),
        ("TD", MOD_TOUCH_DEVICE),
        ("HD", MOD_HIDDEN),
        ("HR", MOD_HARD_ROCK),
        ("SD", MOD_SUDDEN_DEATH),
        ("DT", MOD_DOUBLE_TIME),
        ("RX", MOD_RELAX),
        ("HT", MOD_HALF_TIME),
        ("NC", MOD_NIGHTCORE),
        ("FL", MOD_FLASHLIGHT),
        ("AT", MOD_AUTOPLAY),
        ("SO", MOD_SPUN_OUT),
        ("AP", MOD_AUTOPILOT),
        ("PF", MOD_PERFECT),
        ("V2", MOD_SCORE_V2),
        ("SV2", MOD_SCORE_V2),
    ];
    aliases.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(b.0)));
    aliases
}

pub fn has_easy(mods: i32) -> bool {
    has_mod(mods, MOD_EASY)
}

pub fn has_hidden(mods: i32) -> bool {
    has_mod(mods, MOD_HIDDEN)
}

pub fn has_hard_rock(mods: i32) -> bool {
    has_mod(mods, MOD_HARD_ROCK)
}

pub fn has_nightcore(mods: i32) -> bool {
    has_mod(mods, MOD_NIGHTCORE)
}

pub fn has_flashlight(mods: i32) -> bool {
    has_mod(mods, MOD_FLASHLIGHT)
}

pub fn has_spun_out(mods: i32) -> bool {
    has_mod(mods, MOD_SPUN_OUT)
}

pub fn has_perfect(mods: i32) -> bool {
    has_mod(mods, MOD_PERFECT)
}

fn has_mod(mods: i32, bit: i32) -> bool {
    mods & bit != 0
}

pub fn is_default_clock_rate(clock_rate: f64) -> bool {
    (clock_rate - 1.0).abs() < 0.001
}

pub fn output_duration_from_gameplay(gameplay_duration_ms: u32, clock_rate: f64) -> u32 {
    if gameplay_duration_ms == 0 {
        return 0;
    }

    (f64::from(gameplay_duration_ms) / safe_clock_rate(clock_rate))
        .ceil()
        .max(1.0) as u32
}

pub fn gameplay_time_at(start_ms: i32, output_elapsed_ms: i32, clock_rate: f64) -> i32 {
    start_ms
        .saturating_add((f64::from(output_elapsed_ms) * safe_clock_rate(clock_rate)).round() as i32)
}

pub fn output_time_from_gameplay_delta(delta_ms: i32, clock_rate: f64) -> i32 {
    (f64::from(delta_ms) / safe_clock_rate(clock_rate)).round() as i32
}

fn safe_clock_rate(clock_rate: f64) -> f64 {
    if clock_rate.is_finite() && clock_rate > 0.001 {
        clock_rate
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MOD_AUTOPLAY, MOD_DOUBLE_TIME, MOD_HALF_TIME, MOD_NIGHTCORE, MOD_PERFECT, MOD_SUDDEN_DEATH,
        clock_rate_from_mods, display_mods, gameplay_time_at, has_flashlight, has_hard_rock,
        has_hidden, output_duration_from_gameplay, output_time_from_gameplay_delta, parse_mods,
    };

    #[test]
    fn detects_speed_mod_clock_rates() {
        assert_eq!(clock_rate_from_mods(0), 1.0);
        assert_eq!(clock_rate_from_mods(MOD_DOUBLE_TIME), 1.5);
        assert_eq!(clock_rate_from_mods(MOD_NIGHTCORE), 1.5);
        assert_eq!(clock_rate_from_mods(MOD_HALF_TIME), 0.75);
        assert_eq!(clock_rate_from_mods(MOD_NIGHTCORE | MOD_DOUBLE_TIME), 1.5);
    }

    #[test]
    fn hides_implied_mods_for_display() {
        assert_eq!(
            display_mods(MOD_NIGHTCORE | MOD_DOUBLE_TIME) & MOD_DOUBLE_TIME,
            0
        );
        assert_eq!(
            display_mods(MOD_PERFECT | MOD_SUDDEN_DEATH) & MOD_SUDDEN_DEATH,
            0
        );
    }

    #[test]
    fn parses_mod_lists_and_concatenated_acronyms() {
        let hddt = parse_mods("HD,DT").expect("mod list should parse");
        assert!(has_hidden(hddt));
        assert_eq!(clock_rate_from_mods(hddt), 1.5);

        let hddt = parse_mods("HDDT").expect("concatenated speed mod should parse");
        assert!(has_hidden(hddt));
        assert_eq!(clock_rate_from_mods(hddt), 1.5);

        let auto_hddt = parse_mods("AUTO,HDDT").expect("mixed list should parse");
        assert!(has_hidden(auto_hddt));
        assert_ne!(auto_hddt & MOD_AUTOPLAY, 0);
        assert_eq!(clock_rate_from_mods(auto_hddt), 1.5);

        let auto_hddt = parse_mods("auto+HDDT").expect("mixed plus list should parse");
        assert!(has_hidden(auto_hddt));
        assert_ne!(auto_hddt & MOD_AUTOPLAY, 0);
        assert_eq!(clock_rate_from_mods(auto_hddt), 1.5);

        let hdhrfl = parse_mods("HDHRFL").expect("concatenated mods should parse");
        assert!(has_hidden(hdhrfl));
        assert!(has_hard_rock(hdhrfl));
        assert!(has_flashlight(hdhrfl));
    }

    #[test]
    fn rejects_non_standard_mode_mod_acronyms() {
        assert!(parse_mods("4K").is_err());
        assert!(parse_mods("FI").is_err());
        assert!(parse_mods("MR").is_err());
    }

    #[test]
    fn maps_between_output_and_gameplay_time() {
        assert_eq!(output_duration_from_gameplay(1_000, 1.5), 667);
        assert_eq!(output_duration_from_gameplay(1_000, 0.75), 1334);
        assert_eq!(gameplay_time_at(10_000, 500, 1.5), 10_750);
        assert_eq!(output_time_from_gameplay_delta(750, 1.5), 500);
    }
}
