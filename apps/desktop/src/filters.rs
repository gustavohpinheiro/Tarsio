// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! The picture filters of the player (`playerFilter`) as mpv GPU shaders, which keep hardware
//! decoding. The colour matrices are those of the Android player (`VideoFilterMatrix.kt`), applied
//! in linear light.

use std::path::{Path, PathBuf};

/// Name and 3x3 matrix by rows (output R, G, B).
pub const FILTERS: [(&str, [f64; 9]); 4] = [
    ("bw", [0.2126, 0.7152, 0.0722, 0.2126, 0.7152, 0.0722, 0.2126, 0.7152, 0.0722]),
    ("sepia", [0.393, 0.769, 0.189, 0.349, 0.686, 0.168, 0.272, 0.534, 0.131]),
    ("warm", [1.0, 0.0, 0.0, 0.0, 0.8, 0.0, 0.0, 0.0, 0.52]),
    ("dim", [0.35, 0.0, 0.0, 0.0, 0.35, 0.0, 0.0, 0.0, 0.35]),
];

fn shader(matrix: &[f64; 9]) -> String {
    let row = |i: usize| format!("vec3({:?}, {:?}, {:?})", matrix[i], matrix[i + 1], matrix[i + 2]);
    format!(
        "//!HOOK MAIN\n//!BIND HOOKED\n//!DESC Tarsio picture filter\nvec4 hook() {{\n    \
         vec4 color = HOOKED_texOff(0);\n    vec3 light = pow(max(color.rgb, 0.0), vec3(2.2));\n    \
         vec3 mixed = vec3(dot({}, light), dot({}, light), dot({}, light));\n    \
         color.rgb = pow(clamp(mixed, 0.0, 1.0), vec3(1.0 / 2.2));\n    return color;\n}}\n",
        row(0),
        row(3),
        row(6)
    )
}

/// Writes the shader of `name` into `folder` and returns it; `None` for "normal" or an unknown name.
pub fn shader_file(folder: &Path, name: &str) -> Option<PathBuf> {
    let (_, matrix) = FILTERS.iter().find(|(filter, _)| *filter == name)?;
    std::fs::create_dir_all(folder).ok()?;
    let path = folder.join(format!("{name}.glsl"));
    std::fs::write(&path, shader(matrix)).ok()?;
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_matrices_are_those_of_the_android_player() {
        let kotlin = include_str!(
            "../../android_tv/app/src/main/kotlin/io/github/gustavohpinheiro/tarsio/player/VideoFilterMatrix.kt"
        );
        for (name, matrix) in FILTERS {
            let start = kotlin.find(&format!("\"{name}\" -> rgb(")).expect(name);
            let block = &kotlin[start..start + kotlin[start..].find(')').expect("end")];
            let numbers: Vec<f64> = block[block.find('(').expect("call") + 1..]
                .split(',')
                .filter_map(|n| n.trim().trim_end_matches('f').parse().ok())
                .collect();
            assert_eq!(numbers, matrix, "{name}");
        }
    }

    #[test]
    fn only_known_filters_have_a_shader() {
        let folder = std::env::temp_dir().join(format!("tarsio-shaders-{}", std::process::id()));
        assert!(shader_file(&folder, "normal").is_none());
        assert!(shader_file(&folder, "../x").is_none());
        let written = std::fs::read_to_string(shader_file(&folder, "dim").expect("dim")).expect("read");
        assert!(written.contains("//!HOOK MAIN") && written.contains("vec3(0.35, 0.0, 0.0)"));
        let _ = std::fs::remove_dir_all(folder);
    }
}
