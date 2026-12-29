//! GPUI exposes one name per DirectWrite family in the current locale.
//! Keep the other names searchable, preferring English across locale changes.
use ::windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory3, IDWriteLocalizedStrings,
};

pub(super) fn families() -> Vec<Vec<String>> {
    // SAFETY: DirectWrite owns the returned interfaces. Exclude downloadable
    // fonts and ask for an up-to-date snapshot of locally installed families.
    let collection = unsafe {
        let Ok(factory) = DWriteCreateFactory::<IDWriteFactory3>(DWRITE_FACTORY_TYPE_SHARED) else {
            return Vec::new();
        };
        let mut fonts = None;
        if factory
            .GetSystemFontCollection(false, &mut fonts, true)
            .is_err()
        {
            return Vec::new();
        }
        fonts
    };
    let Some(collection) = collection else {
        return Vec::new();
    };
    // SAFETY: all indices refer to this same immutable collection.
    (0..unsafe { collection.GetFontFamilyCount() })
        .filter_map(|index| {
            let names = unsafe {
                collection
                    .GetFontFamily(index)
                    .ok()?
                    .GetFamilyNames()
                    .ok()?
            };
            let aliases = family_names(&names);
            (!aliases.is_empty()).then_some(aliases)
        })
        .collect()
}

fn family_names(names: &IDWriteLocalizedStrings) -> Vec<String> {
    let mut aliases = Vec::new();
    let mut preferred = 0;
    // SAFETY: each index is checked against GetCount. The slice lengths
    // passed by the bindings include space for the terminating NUL.
    for index in 0..unsafe { names.GetCount() } {
        let Ok(len @ 1..=256) = (unsafe { names.GetStringLength(index) }) else {
            continue;
        };
        let mut buffer = [0; 257];
        if unsafe { names.GetString(index, &mut buffer) }.is_err() {
            continue;
        }
        let Ok(name) = String::from_utf16(&buffer[..len as usize]) else {
            continue;
        };
        if name.len() > 256 || name.chars().any(char::is_control) {
            continue;
        }
        let position = aliases
            .iter()
            .position(|existing| existing == &name)
            .unwrap_or_else(|| {
                aliases.push(name);
                aliases.len() - 1
            });
        let mut locale = [0; 85];
        if unsafe { names.GetLocaleName(index, &mut locale) }.is_ok()
            && String::from_utf16_lossy(&locale[..2]).eq_ignore_ascii_case("en")
        {
            preferred = position;
        }
    }
    if preferred != 0 {
        aliases.swap(0, preferred);
    }
    aliases
}

#[cfg(test)]
mod tests {
    #[test]
    fn local_families_include_searchable_aliases() {
        let families = super::families();
        assert!(!families.is_empty());
        for aliases in &families {
            assert!(!aliases.is_empty());
            if aliases.iter().any(|name| name == "等距更纱黑体 SC") {
                assert_eq!(aliases[0], "Sarasa Mono SC");
                println!("DirectWrite: {aliases:?}");
            }
        }
    }
}
