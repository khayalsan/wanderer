//! Shared Skip/Keep both policy. Callers check candidates through the
//! reviewed destination and still publish with their native no-replace API.
use serde::Deserialize;

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum ConflictChoice {
    #[default]
    Skip,
    KeepBoth,
}

fn native_width(text: &str) -> usize {
    if cfg!(target_os = "windows") { text.encode_utf16().count() } else { text.len() }
}

pub(super) fn choose_name(
    name: &str,
    directory: bool,
    choice: ConflictChoice,
    mut occupied: impl FnMut(&str) -> Result<bool, String>,
) -> Result<Option<String>, String> {
    if !occupied(name)? { return Ok(Some(name.to_owned())); }
    if matches!(choice, ConflictChoice::Skip) { return Ok(None); }

    let (stem, extension) = if directory {
        (name, "")
    } else {
        name.rsplit_once('.').filter(|(stem, extension)| !stem.is_empty() && !extension.is_empty())
            .map_or((name, ""), |(stem, extension)| (stem, &name[name.len() - extension.len() - 1..]))
    };
    // Preserve extensions and never split a Unicode scalar. A bounded
    // search avoids an unresponsive transfer in a densely named directory.
    for number in 2..=1000 {
        let suffix = format!(" ({number})");
        let available = 255usize.saturating_sub(native_width(&suffix) + native_width(extension));
        let mut taken = 0;
        let base: String = stem.chars().take_while(|ch| {
            taken += if cfg!(target_os = "windows") { ch.len_utf16() } else { ch.len_utf8() };
            taken <= available
        }).collect();
        if base.is_empty() { return Err("The name is too long to keep both. Rename the source, then try again.".into()); }
        let candidate = format!("{base}{suffix}{extension}");
        if !occupied(&candidate)? { return Ok(Some(candidate)); }
    }
    Err("No alternate name was available. Rename the source, then try again.".into())
}
