//! Parsing of chat messages into bot commands.

#[derive(Debug, PartialEq)]
pub enum Command {
    Play(String),
    Search(String),
    Pick(usize),
    Playlist(String),
    ShowQueue,
    NowPlaying,
    Skip,
    Remove(Option<usize>),
    Shuffle,
    Clear,
    Stop,
    Volume(Option<String>),
    Help,
}

/// TeamSpeak clients wrap links in `[URL]` BBCode, which has to be removed first.
fn strip_bbcode(text: &str) -> String {
    let mut out = text.to_string();
    for tag in ["[URL]", "[/URL]", "[url]", "[/url]"] {
        out = out.replace(tag, "");
    }
    out
}

pub fn parse(message: &str) -> Option<Command> {
    let text = strip_bbcode(message);
    let text = text.trim().strip_prefix('!')?;
    let (name, arg) = match text.split_once(char::is_whitespace) {
        Some((name, arg)) => (name, arg.trim()),
        None => (text, ""),
    };
    let arg = arg.to_string();
    Some(match name.to_ascii_lowercase().as_str() {
        "y" | "yt" => Command::Play(arg),
        "ys" => Command::Search(arg),
        "yp" => Command::Playlist(arg),
        "1" => Command::Pick(1),
        "2" => Command::Pick(2),
        "3" => Command::Pick(3),
        "4" => Command::Pick(4),
        "5" => Command::Pick(5),
        "q" | "queue" => Command::ShowQueue,
        "np" => Command::NowPlaying,
        "skip" | "next" => Command::Skip,
        "remove" => Command::Remove(arg.parse().ok()),
        "shuffle" => Command::Shuffle,
        "clear" => Command::Clear,
        "stop" => Command::Stop,
        "vol" => Command::Volume((!arg.is_empty()).then_some(arg)),
        "yh" => Command::Help,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_commands_and_ignores_chat() {
        assert_eq!(parse("  !SKIP "), Some(Command::Skip));
        assert_eq!(
            parse("!ys daft punk"),
            Some(Command::Search("daft punk".into()))
        );
        assert_eq!(parse("!3"), Some(Command::Pick(3)));
        assert_eq!(parse("!vol"), Some(Command::Volume(None)));
        assert_eq!(parse("!vol 40"), Some(Command::Volume(Some("40".into()))));
        assert_eq!(parse("!remove x"), Some(Command::Remove(None)));
        assert_eq!(parse("hello !skip"), None);
        assert_eq!(parse("!unknown"), None);
    }

    #[test]
    fn removes_url_tags_added_by_the_client() {
        assert_eq!(
            parse("!y [URL]https://youtu.be/jNQXAC9IVRw[/URL]"),
            Some(Command::Play("https://youtu.be/jNQXAC9IVRw".into()))
        );
    }
}
