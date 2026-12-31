use std::path::Path;

/// The watch pattern that matches only the file at `path`, which has no `.` or `..` component.
pub fn path_to_watch_pattern(path: &Path) -> String {
    let path = path.to_string_lossy();
    let mut out = String::with_capacity(path.len());
    for ch in path.chars() {
        match ch {
            '\\' => out.push('/'),
            // escape path characters that have special meaning in glob patterns
            '*' | '?' | '[' | ']' | '{' | '}' | ',' | '!' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::path_to_watch_pattern;

    #[test]
    fn test_path_to_watch_pattern() {
        for (path, pattern) in [
            ("config/robusta.yaml", "config/robusta.yaml"),
            ("/home/robusta.yaml", "/home/robusta.yaml"),
            (r"C:\home\robusta.yaml", "C:/home/robusta.yaml"),
            ("[a]/{b,c}!.yaml", r"\[a\]/\{b\,c\}\!.yaml"),
        ] {
            assert_eq!(path_to_watch_pattern(Path::new(path)), pattern);
        }
    }
}
