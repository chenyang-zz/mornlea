/// Drop `#[cfg(test)]` items (brace-matched) and line comments so an early
/// test module cannot hide later production source from the guard.
pub(super) fn production_source(text: &str) -> String {
    strip_cfg_test_items(text)
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn strip_cfg_test_items(source: &str) -> String {
    let lines: Vec<&str> = source.lines().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim_start();
        // Same-line form: `#[cfg(test)] hooks: ...` — drop the whole line.
        if trimmed.starts_with("#[cfg(test)]") && trimmed != "#[cfg(test)]" {
            i += 1;
            continue;
        }
        if trimmed == "#[cfg(test)]" {
            i = skip_cfg_test_item(&lines, i);
            continue;
        }
        out.push(lines[i]);
        i += 1;
    }
    out.join("\n")
}

fn skip_cfg_test_item(lines: &[&str], start: usize) -> usize {
    let mut i = start + 1;
    while i < lines.len() {
        let t = lines[i].trim_start();
        if t.is_empty() || t.starts_with("//") || t.starts_with("#[") {
            i += 1;
            continue;
        }
        break;
    }
    if i >= lines.len() {
        return i;
    }
    let mut depth = 0isize;
    let mut seen_brace = false;
    while i < lines.len() {
        let line = lines[i];
        for ch in line.chars() {
            match ch {
                '{' => {
                    depth += 1;
                    seen_brace = true;
                }
                '}' => depth -= 1,
                _ => {}
            }
        }
        i += 1;
        let t = line.trim_end();
        if !seen_brace && (t.ends_with(';') || t.ends_with(',')) {
            break;
        }
        if seen_brace && depth <= 0 {
            break;
        }
    }
    i
}
