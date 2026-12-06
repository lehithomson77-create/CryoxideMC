//! Banner patterns: the layers a loom adds (each a pattern in a dye
//! colour), the ones anyone can make and the ones that need a pattern item.

/// Patterns the loom offers with just a banner and a dye.
pub const BASIC: &[&str] = &[
    "stripe_bottom", "stripe_top", "stripe_left", "stripe_right", "stripe_center", "stripe_middle",
    "stripe_downright", "stripe_downleft", "small_stripes", "cross", "straight_cross",
    "square_bottom_left", "square_bottom_right", "square_top_left", "square_top_right",
    "triangle_bottom", "triangle_top", "triangles_bottom", "triangles_top",
    "diagonal_left", "diagonal_right", "diagonal_up_left", "diagonal_up_right",
    "circle", "rhombus", "half_vertical", "half_horizontal", "half_vertical_right", "half_horizontal_bottom",
    "border", "gradient", "gradient_up",
];

/// Patterns that need their banner pattern item in the loom.
pub const FROM_ITEMS: &[(&str, &str)] = &[
    ("creeper_banner_pattern", "creeper"),
    ("skull_banner_pattern", "skull"),
    ("flower_banner_pattern", "flower"),
    ("mojang_banner_pattern", "mojang"),
    ("globe_banner_pattern", "globe"),
    ("piglin_banner_pattern", "piglin"),
    ("flow_banner_pattern", "flow"),
    ("guster_banner_pattern", "guster"),
    ("field_masoned_banner_pattern", "bricks"),
    ("bordure_indented_banner_pattern", "curly_border"),
];

/// Every pattern, for loading their pictures.
pub fn all() -> impl Iterator<Item = &'static str> {
    BASIC.iter().copied().chain(FROM_ITEMS.iter().map(|(_, p)| *p))
}

/// How many layers a banner can have.
pub const MAX_LAYERS: usize = 6;

/// The dye colour an item gives ("red_dye" → "red").
pub fn dye_of(item: &str) -> Option<&str> {
    item.strip_suffix("_dye")
}

/// What the loom can make now: the basic patterns, plus the one from the
/// pattern item if there is one.
pub fn choices(pattern_item: Option<&str>) -> Vec<String> {
    let mut out: Vec<String> = BASIC.iter().map(|s| s.to_string()).collect();
    if let Some(p) = pattern_item.and_then(|i| FROM_ITEMS.iter().find(|(n, _)| *n == i)) {
        out.insert(0, p.1.to_string());
    }
    out
}

/// A pattern as people would say it ("stripe_bottom" → "Base").
pub fn pretty(pattern: &str) -> String {
    let named = match pattern {
        "stripe_bottom" => "Base",
        "stripe_top" => "Chief",
        "stripe_left" => "Pale Dexter",
        "stripe_right" => "Pale Sinister",
        "stripe_center" => "Pale",
        "stripe_middle" => "Fess",
        "stripe_downright" => "Bend",
        "stripe_downleft" => "Bend Sinister",
        "small_stripes" => "Paly",
        "cross" => "Saltire",
        "straight_cross" => "Cross",
        "triangle_bottom" => "Chevron",
        "triangle_top" => "Inverted Chevron",
        "triangles_bottom" => "Base Indented",
        "triangles_top" => "Chief Indented",
        "circle" => "Roundel",
        "rhombus" => "Lozenge",
        "border" => "Bordure",
        "curly_border" => "Bordure Indented",
        "bricks" => "Field Masoned",
        "gradient" => "Gradient",
        "gradient_up" => "Base Gradient",
        _ => "",
    };
    if !named.is_empty() {
        return named.to_string();
    }
    pattern
        .split('_')
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loom_choices() {
        assert_eq!(dye_of("red_dye"), Some("red"));
        assert_eq!(choices(None).len(), BASIC.len());
        assert_eq!(choices(Some("creeper_banner_pattern"))[0], "creeper");
        assert_eq!(pretty("stripe_bottom"), "Base");
        assert_eq!(pretty("square_top_left"), "Square Top Left");
    }
}
