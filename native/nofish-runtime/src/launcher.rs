// The host supplies normalized UTF-16 including its existing offline pinyin index.
// Ordinal UTF-16 matching also handles a surrogate pair at an arbitrary offset.
fn contains(text: &[u16], needle: &[u16]) -> bool {
    if needle.len() == 1 {
        return text.contains(&needle[0]);
    }
    text.windows(needle.len())
        .any(|w| w[0] == needle[0] && w == needle)
}

pub fn rank(q: &[u16], name: &[u16], full: &[u16], initials: &[u16]) -> i32 {
    if q.is_empty() {
        return -1;
    }
    if name == q {
        0
    } else if name.starts_with(q) {
        1
    } else if contains(full, q) {
        2
    } else if contains(initials, q) {
        3
    } else if contains(name, q) {
        4
    } else {
        -1
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rank_precedence() {
        let name: Vec<_> = "文件搜索".encode_utf16().collect();
        assert_eq!(rank(&name, &name, &[], &[]), 0);
        assert_eq!(rank(&name[..1], &name, &[], &[]), 1);
        assert_eq!(rank(&name[2..], &name, &[], &[]), 4);
        assert_eq!(rank(&[65], &name, &[65], &[65]), 2);
        assert_eq!(rank(&[65], &name, &[66], &[65]), 3);
        assert_eq!(rank(&[], &name, &[], &[]), -1);
    }
}
