mod assets;
mod beatmap;
mod cli;
mod frame;
mod hash;
mod osu_mods;
mod render;
mod replay;
mod timeline;
mod video;

use cli::Command;

fn main() {
    let command = match cli::parse(std::env::args().skip(1)) {
        Ok(command) => command,
        Err(message) => {
            eprintln!("{}", error_json("cli", &message));
            std::process::exit(2);
        }
    };

    match command {
        Command::Help => {
            println!("{}", cli::help_text());
        }
        Command::Render(args) => {
            let result = match video::render_video(args) {
                Ok(result) => result,
                Err(message) => {
                    eprintln!("{}", error_json("render", &message));
                    std::process::exit(1);
                }
            };
            println!("{}", result.to_json());
        }
        Command::Autoplay(args) => {
            let result = match video::render_autoplay_video(args) {
                Ok(result) => result,
                Err(message) => {
                    eprintln!("{}", error_json("autoplay", &message));
                    std::process::exit(1);
                }
            };
            println!("{}", result.to_json());
        }
        Command::Frame(args) => {
            let result = match frame::render_frame_from_args(args) {
                Ok(result) => result,
                Err(message) => {
                    eprintln!("{}", error_json("frame", &message));
                    std::process::exit(1);
                }
            };
            println!("{}", result.to_json());
        }
        Command::Frames(args) => {
            let result = match frame::render_frame_sequence_from_args(args) {
                Ok(result) => result,
                Err(message) => {
                    eprintln!("{}", error_json("frames", &message));
                    std::process::exit(1);
                }
            };
            println!("{}", result.to_json());
        }
        Command::FramesRaw(args) => {
            let result = match frame::benchmark_raw_frames_from_args(args) {
                Ok(result) => result,
                Err(message) => {
                    eprintln!("{}", error_json("frames-raw", &message));
                    std::process::exit(1);
                }
            };
            println!("{}", result.to_json());
        }
        Command::VideoPrototype(args) => {
            let result = match video::render_video_prototype(args) {
                Ok(result) => result,
                Err(message) => {
                    eprintln!("{}", error_json("video-prototype", &message));
                    std::process::exit(1);
                }
            };
            println!("{}", result.to_json());
        }
    }
}

fn error_json(stage: &str, message: &str) -> String {
    format!(
        concat!(
            "{{\n",
            "  \"ok\": false,\n",
            "  \"stage\": \"{}\",\n",
            "  \"error\": \"{}\"\n",
            "}}"
        ),
        escape_json(stage),
        escape_json(message)
    )
}

fn escape_json(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}
