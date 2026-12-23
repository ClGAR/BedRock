//! Task checkbox toggle helper preserving line endings and skipping fenced code blocks.

fn parse_fence_open(line: &str) -> Option<(char, usize)> {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() && i < 3 && bytes[i] == b' ' {
        i += 1;
    }
    let ch = *bytes.get(i)? as char;
    if ch != '`' && ch != '~' {
        return None;
    }
    let mut len = 0;
    while i + len < bytes.len() && bytes[i + len] == ch as u8 {
        len += 1;
    }
    if len < 3 {
        return None;
    }
    // CommonMark: backtick fence info strings cannot contain backticks.
    if ch == '`' && line[i + len..].contains('`') {
        return None;
    }
    Some((ch, len))
}

fn is_fence_close(line: &str, ch: char, min_len: usize) -> bool {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() && i < 3 && bytes[i] == b' ' {
        i += 1;
    }
    let mut len = 0;
    while i + len < bytes.len() && bytes[i + len] == ch as u8 {
        len += 1;
    }
    len >= min_len && line[i + len..].trim().is_empty()
}

/// Returns the byte offset of the task state character (`' '`, `'x'`, `'X'`)
/// for lines matching `^(\s*[-*]\s*\[)([ xX])(\]\s.*)$`.
fn task_state_byte_offset(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
        i += 1;
    }
    if !matches!(bytes.get(i), Some(b'-' | b'*')) {
        return None;
    }
    i += 1;
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
        i += 1;
    }
    if bytes.get(i) != Some(&b'[') {
        return None;
    }
    let state_offset = i + 1;
    if !matches!(bytes.get(state_offset), Some(b' ' | b'x' | b'X')) {
        return None;
    }
    if bytes.get(state_offset + 1) != Some(&b']') {
        return None;
    }
    if !matches!(bytes.get(state_offset + 2), Some(b' ' | b'\t')) {
        return None;
    }
    Some(state_offset)
}

/// Toggles the `target_task_index`-th Markdown task checkbox outside fenced code blocks.
/// Preserves original line endings (`\r\n` vs `\n`) and trailing newline presence.
pub fn toggle_task_line(markdown: &str, target_task_index: usize) -> Option<String> {
    let mut out = String::with_capacity(markdown.len());
    let mut active_fence: Option<(char, usize)> = None;
    let mut task_idx = 0usize;
    let mut toggled = false;

    for chunk in markdown.split_inclusive('\n') {
        let (body, eol) = if let Some(s) = chunk.strip_suffix("\r\n") {
            (s, "\r\n")
        } else if let Some(s) = chunk.strip_suffix('\n') {
            (s, "\n")
        } else {
            (chunk, "")
        };

        if let Some((ch, min_len)) = active_fence {
            if is_fence_close(body, ch, min_len) {
                active_fence = None;
            }
            out.push_str(chunk);
            continue;
        }

        if let Some(fence) = parse_fence_open(body) {
            active_fence = Some(fence);
            out.push_str(chunk);
            continue;
        }

        if let Some(state_offset) = task_state_byte_offset(body) {
            if task_idx == target_task_index {
                let replacement = match body.as_bytes()[state_offset] {
                    b' ' => 'x',
                    b'x' | b'X' => ' ',
                    _ => 'x',
                };
                out.push_str(&body[..state_offset]);
                out.push(replacement);
                out.push_str(&body[state_offset + 1..]);
                out.push_str(eol);
                toggled = true;
            } else {
                out.push_str(chunk);
            }
            task_idx += 1;
        } else {
            out.push_str(chunk);
        }
    }

    if toggled {
        Some(out)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_task_line_toggles_outside_fences_and_skips_code_blocks() {
        let md = "\
# Tasks\r\n\
- [ ] First task\r\n\
```markdown\r\n\
- [ ] Inside backtick fence\r\n\
```\r\n\
~~~\r\n\
- [ ] Inside tilde fence\r\n\
~~~\r\n\
- [X] Second real task\r\n\
* [x] Third real task";

        let after_first = toggle_task_line(md, 0).expect("toggle 0");
        assert!(after_first.contains("- [x] First task\r\n"));
        assert!(after_first.contains("- [ ] Inside backtick fence\r\n"));
        assert!(after_first.contains("- [ ] Inside tilde fence\r\n"));
        assert!(after_first.contains("- [X] Second real task\r\n"));
        assert!(after_first.ends_with("* [x] Third real task"));

        let after_second = toggle_task_line(&after_first, 1).expect("toggle 1");
        assert!(after_second.contains("- [ ] Second real task\r\n"));
        assert!(after_second.contains("- [ ] Inside backtick fence\r\n"));

        let after_third = toggle_task_line(&after_second, 2).expect("toggle 2");
        assert!(after_third.ends_with("* [ ] Third real task"));

        assert!(toggle_task_line(md, 3).is_none());
    }
}
