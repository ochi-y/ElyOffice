//! Legacy families and their modern counterparts.

pub(crate) const GB2312: [(&str, &str); 2] = [("仿宋", "FangSong"), ("楷体", "KaiTi")];

/// Every face actually drawn must belong to the matching family.
pub fn compatible_font(requested: &str, used: &[String]) -> bool {
    let Some((base, suffix)) = requested.rsplit_once('_') else {
        return false;
    };
    if used.is_empty() || !suffix.eq_ignore_ascii_case("GB2312") {
        return false;
    }
    GB2312.iter().any(|&(local, english)| {
        let matches = |name: &str| name == local || name.eq_ignore_ascii_case(english);
        matches(base) && used.iter().all(|name| matches(name))
    })
}
