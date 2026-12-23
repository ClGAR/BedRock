//! Finds the parts of code that get a color, made for the languages that are common in notes.

use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Comment,
    Text,
    Number,
    Keyword,
    Value,
    Call,
}

pub struct Language {
    names: &'static [&'static str],
    /// Starts of comments that end with the line.
    comments: &'static [&'static str],
    /// Things that can go over several lines.
    long: &'static [(&'static str, &'static str, Kind)],
    quotes: &'static str,
    keywords: &'static str,
    values: &'static str,
}

const C_COMMENT: (&str, &str, Kind) = ("/*", "*/", Kind::Comment);

const LANGUAGES: [Language; 14] = [
    Language {
        names: &["lua", "luau"],
        comments: &["--"],
        long: &[("--[[", "]]", Kind::Comment), ("--[=[", "]=]", Kind::Comment), ("[[", "]]", Kind::Text), ("[=[", "]=]", Kind::Text)],
        quotes: "\"'`",
        keywords: "and break continue do else elseif end export for function if in local not or repeat return then type until while",
        values: "nil true false self",
    },
    Language {
        names: &["python", "py"],
        comments: &["#"],
        long: &[("\"\"\"", "\"\"\"", Kind::Text), ("'''", "'''", Kind::Text)],
        quotes: "\"'",
        keywords: "and as assert async await break class continue def del elif else except finally for from global if import in is lambda match nonlocal not or pass raise return try while with yield",
        values: "None True False self",
    },
    Language {
        names: &["js", "javascript", "jsx", "ts", "typescript", "tsx", "mjs"],
        comments: &["//"],
        long: &[C_COMMENT, ("`", "`", Kind::Text)],
        quotes: "\"'",
        keywords: "abstract as async await break case catch class const continue declare default delete do else enum export extends finally for from function get if implements import in instanceof interface let namespace new of private protected public readonly return set static super switch throw try type typeof var void while yield",
        values: "null undefined true false this NaN",
    },
    Language {
        names: &["rust", "rs"],
        comments: &["//"],
        long: &[C_COMMENT],
        quotes: "\"",
        keywords: "as async await break const continue crate dyn else enum extern fn for if impl in let loop match mod move mut pub ref return static struct super trait type unsafe use where while",
        values: "true false self Self None Some Ok Err",
    },
    Language {
        names: &["c", "cpp", "c++", "h", "hpp", "cs", "csharp", "java", "kotlin", "kt", "go", "swift", "dart", "glsl", "hlsl"],
        comments: &["//"],
        long: &[C_COMMENT],
        quotes: "\"'",
        keywords: "abstract as async auto await bool break byte case catch chan char class const continue data default defer delete do double else enum explicit extends extern final finally float for foreach func fun go goto if implements import in inline int interface internal is let long map namespace new open operator out override package private protected public range readonly ref return sealed select short signed sizeof static string struct super switch template throw throws try type typedef typename union unsigned using val var virtual void volatile when where while",
        values: "true false null nil nullptr this self",
    },
    Language {
        names: &["bash", "sh", "shell", "zsh", "console"],
        comments: &["#"],
        long: &[],
        quotes: "\"'",
        keywords: "case do done elif else esac export fi for function if in local return set then unset until while cd echo exit source sudo",
        values: "true false",
    },
    Language {
        names: &["powershell", "ps1", "pwsh"],
        comments: &["#"],
        long: &[("<#", "#>", Kind::Comment)],
        quotes: "\"'",
        keywords: "begin break catch class continue do else elseif end exit filter finally for foreach function if in param process return switch throw trap try until using while",
        values: "$true $false $null",
    },
    Language {
        names: &["json", "json5", "jsonc"],
        comments: &["//"],
        long: &[C_COMMENT],
        quotes: "\"'",
        keywords: "",
        values: "true false null",
    },
    Language {
        names: &["yaml", "yml", "toml", "ini", "conf", "gitignore", "gitattributes", "dockerfile", "makefile"],
        comments: &["#", ";"],
        long: &[("\"\"\"", "\"\"\"", Kind::Text)],
        quotes: "\"'",
        keywords: "",
        values: "true false null yes no on off",
    },
    Language {
        names: &["css", "scss", "less"],
        comments: &[],
        long: &[C_COMMENT],
        quotes: "\"'",
        keywords: "@media @import @keyframes @font-face @supports @layer !important",
        values: "auto none inherit initial",
    },
    Language {
        names: &["html", "xml", "svg", "vue", "svelte"],
        comments: &[],
        long: &[("<!--", "-->", Kind::Comment)],
        quotes: "\"'",
        keywords: "",
        values: "",
    },
    Language {
        names: &["sql", "postgres", "postgresql", "sqlite", "mysql"],
        comments: &["--"],
        long: &[C_COMMENT],
        quotes: "\"'",
        keywords: "add all alter and as asc begin between by case column commit constraint create cross default delete desc distinct drop else end exists foreign from full group having if in index inner insert into is join key left like limit not on or order outer primary references returning right rollback select set table then union unique update using values view when where with",
        values: "null true false",
    },
    Language {
        names: &["php"],
        comments: &["//", "#"],
        long: &[C_COMMENT],
        quotes: "\"'",
        keywords: "abstract as break case catch class const continue default do echo else elseif extends final finally fn for foreach function if implements interface namespace new private protected public return static switch throw trait try use var while",
        values: "null true false $this",
    },
    Language {
        names: &["ruby", "rb"],
        comments: &["#"],
        long: &[("=begin", "=end", Kind::Comment)],
        quotes: "\"'",
        keywords: "alias and begin break case class def do else elsif end ensure for if in module next not or redo rescue retry return super then undef unless until when while yield",
        values: "nil true false self",
    },
];

/// The language with this name, like after ``` in a note.
pub fn language(name: &str) -> Option<&'static Language> {
    let name = name.split([' ', ',', '{', ':']).next()?.to_lowercase();
    LANGUAGES.iter().find(|language| language.names.contains(&name.as_str()))
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$' || c == '@' || c == '!'
}

/// The colored parts of a line. `open` is the entry of `long` the line starts in, and is
/// changed to the one it ends in.
pub fn color_line(language: &Language, line: &str, open: &mut Option<usize>) -> Vec<(Range<usize>, Kind)> {
    let mut parts = Vec::new();
    let mut at = 0;
    if let Some(number) = *open {
        let (_, close, kind) = language.long[number];
        let Some(end) = line.find(close) else {
            return vec![(0..line.len(), kind)];
        };
        at = end + close.len();
        parts.push((0..at, kind));
        *open = None;
    }
    let is_any_case = language.names.contains(&"sql");
    'line: while let Some(c) = line[at..].chars().next() {
        let rest = &line[at..];
        for (number, (start, close, kind)) in language.long.iter().enumerate() {
            if rest.starts_with(start) {
                let end = rest[start.len()..].find(close).map(|end| at + start.len() + end + close.len());
                *open = if end.is_none() { Some(number) } else { None };
                let end = end.unwrap_or(line.len());
                parts.push((at..end, *kind));
                at = end;
                continue 'line;
            }
        }
        if language.comments.iter().any(|start| rest.starts_with(start)) {
            parts.push((at..line.len(), Kind::Comment));
            break;
        }
        if language.quotes.contains(c) {
            let mut end = line.len();
            let mut is_escaped = false;
            for (i, next) in rest.char_indices().skip(1) {
                if next == c && !is_escaped {
                    end = at + i + c.len_utf8();
                    break;
                }
                is_escaped = next == '\\' && !is_escaped;
            }
            parts.push((at..end, Kind::Text));
            at = end;
            continue;
        }
        if !is_word(c) {
            at += c.len_utf8();
            continue;
        }
        let is_number = c.is_ascii_digit();
        let end = rest
            .char_indices()
            .find(|(_, c)| !(is_word(*c) || is_number && *c == '.'))
            .map_or(line.len(), |(i, _)| at + i);
        let word = &line[at..end];
        let lower = word.to_lowercase();
        let compared = if is_any_case { lower.as_str() } else { word };
        let is_in = |list: &str| list.split(' ').any(|known| known == compared);
        let kind = if is_number {
            Some(Kind::Number)
        } else if is_in(language.keywords) {
            Some(Kind::Keyword)
        } else if is_in(language.values) {
            Some(Kind::Value)
        } else if line[end..].starts_with('(') {
            Some(Kind::Call)
        } else {
            None
        };
        parts.extend(kind.map(|kind| (at..end, kind)));
        at = end;
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(name: &str, code: &str) -> Vec<(String, Kind)> {
        let language = language(name).expect("language");
        let mut open = None;
        let line = |line: &str| -> Vec<(String, Kind)> {
            let parts = color_line(language, line, &mut open);
            parts.into_iter().map(|(range, kind)| (line[range].to_string(), kind)).collect()
        };
        code.lines().flat_map(line).collect()
    }

    #[test]
    fn code_is_colored() {
        use Kind::*;
        let part = |text: &str, kind| (text.to_string(), kind);
        assert_eq!(
            read("lua", "local x = game:GetService(\"A\\\"b\") -- é\nif x == nil then return 1.5 end"),
            [
                part("local", Keyword),
                part("GetService", Call),
                part("\"A\\\"b\"", Text),
                part("-- é", Comment),
                part("if", Keyword),
                part("nil", Value),
                part("then", Keyword),
                part("return", Keyword),
                part("1.5", Number),
                part("end", Keyword),
            ]
        );
        assert_eq!(
            read("lua", "--[[ a\nlocal\nb ]] do\nx = [[é"),
            [part("--[[ a", Comment), part("local", Comment), part("b ]]", Comment), part("do", Keyword), part("[[é", Text)]
        );
        assert_eq!(read("SQL", "SELECT a"), [part("SELECT", Keyword)]);
        assert_eq!(read("py", "x1 = 'open"), [part("'open", Text)]);
        assert!(language("nothing").is_none() && language("").is_none());
    }
}
