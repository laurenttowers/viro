use super::*;
use regex::Regex;
use std::sync::LazyLock;

static HASH: LazyLock<Regex> = LazyLock::new(|| lexer(r"#[^\n]*"));
static LUA: LazyLock<Regex> =
    LazyLock::new(|| lexer(r"--\[\[(?s:.*?)\]\]|--[^\n]*|\[\[(?s:.*?)\]\]"));
static SLASH: LazyLock<Regex> = LazyLock::new(|| lexer(r"/\*(?s:.*?)\*/|//[^\n]*"));

fn lexer(comment: &str) -> Regex {
    Regex::new(&format!(r#"(?P<comment>{comment})|(?P<string>"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|\x60(?:\\.|[^\x60\\])*\x60)|(?P<number>\b(?:0[xX][0-9a-fA-F_]+|\d[\d_]*(?:\.\d+)?))|(?P<word>\$?[\w]+)"#)).unwrap()
}

pub(super) fn syntax(language: &str, text: &str, numbers: bool) -> LayoutJob {
    let language = language.to_ascii_lowercase();
    let re = match language.as_str() {
        "luau" | "lua" => Some(&*LUA),
        "py" | "python" | "bash" | "sh" | "shell" | "powershell" | "ps1" | "pwsh" | "yaml"
        | "yml" => Some(&*HASH),
        "rust" | "rs" | "js" | "ts" | "javascript" | "typescript" | "json" | "jsx" | "tsx" => {
            Some(&*SLASH)
        }
        _ => None,
    };
    let mut job = LayoutJob::default();
    let normal = tokens().text;
    let mut line = 1;
    let digits = text.lines().count().to_string().len();
    let mut start = true;
    let mut emit = |s: &str, color: Color32| {
        for chunk in s.split_inclusive('\n') {
            let format = TextFormat {
                font_id: FontId::monospace(14.),
                color,
                ..Default::default()
            };
            if numbers && start {
                job.append(
                    &format!("{line:>digits$}   "),
                    0.,
                    TextFormat {
                        color: tokens().muted,
                        ..format.clone()
                    },
                );
                line += 1
            }
            job.append(chunk, 0., format);
            start = chunk.ends_with('\n');
        }
    };
    let mut pos = 0;
    if let Some(re) = re {
        for capture in re.captures_iter(text) {
            let token = capture.get(0).unwrap();
            emit(&text[pos..token.start()], normal);
            let word = token.as_str();
            let tail = text[token.end()..].trim_start();
            let color = if capture.name("comment").is_some() {
                tokens().muted
            } else if capture.name("string").is_some() {
                tokens().success
            } else if capture.name("number").is_some() {
                tokens().warning
            } else if matches!(
                word,
                "function"
                    | "local"
                    | "and"
                    | "or"
                    | "not"
                    | "if"
                    | "then"
                    | "else"
                    | "elseif"
                    | "elif"
                    | "do"
                    | "end"
                    | "for"
                    | "while"
                    | "in"
                    | "repeat"
                    | "until"
                    | "return"
                    | "break"
                    | "continue"
                    | "true"
                    | "false"
                    | "True"
                    | "False"
                    | "None"
                    | "null"
                    | "nil"
                    | "type"
                    | "export"
                    | "import"
                    | "require"
                    | "from"
                    | "def"
                    | "class"
                    | "async"
                    | "await"
                    | "with"
                    | "self"
                    | "as"
                    | "fn"
                    | "let"
                    | "var"
                    | "const"
                    | "mut"
                    | "pub"
                    | "impl"
                    | "struct"
                    | "enum"
                    | "trait"
                    | "match"
                    | "use"
                    | "mod"
                    | "move"
                    | "ref"
                    | "done"
                    | "fi"
                    | "case"
                    | "esac"
                    | "foreach"
                    | "param"
                    | "try"
                    | "throw"
                    | "catch"
                    | "new"
                    | "interface"
                    | "extends"
                    | "switch"
                    | "yield"
                    | "pass"
                    | "raise"
                    | "except"
                    | "finally"
            ) {
                tokens().lavender
            } else if matches!(
                word,
                "game"
                    | "workspace"
                    | "script"
                    | "Instance"
                    | "task"
                    | "Enum"
                    | "CFrame"
                    | "Vector3"
                    | "Vector2"
                    | "Color3"
                    | "UDim2"
                    | "Motor6D"
                    | "AnimationController"
                    | "GetService"
                    | "Players"
                    | "TweenService"
                    | "RunService"
                    | "ReplicatedStorage"
                    | "UserInputService"
                    | "ServerStorage"
                    | "WaitForChild"
                    | "FindFirstChild"
                    | "Connect"
                    | "Destroy"
                    | "Humanoid"
            ) || word.starts_with('$')
                || tail.starts_with(':')
            {
                tokens().success
            } else if tail.starts_with('(') {
                tokens().info
            } else {
                normal
            };
            emit(word, color);
            pos = token.end();
        }
    }
    emit(&text[pos..], normal);
    job
}
#[test]
fn luau_stays_literal() {
    let s = "local p = game:GetService(\"Players\") -- [x]\nprint(p)";
    let job = syntax("luau", s, false);
    assert_eq!(job.text, s);
    assert!(job
        .sections
        .iter()
        .any(|s| &job.text[s.byte_range.clone()] == "game"));
    assert_eq!(syntax("lua", s, true).text.lines().count(), 2);
}
