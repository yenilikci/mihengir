//! The densities of common materials.

/// The density of one material.
struct Material {
    /// The names, in lower case with `_` between words.
    names: &'static [&'static str],
    /// In g/cm³.
    density: f64,
}

/// Only grades with a published density. A family such as "steel" or
/// "aluminium" is left out, because its grades differ by several percent.
///
/// The plastics are the densities of the solid material. A printed part with
/// infill is lighter.
const MATERIALS: &[Material] = &[
    // The Aluminum Association's typical value, in the ASM data sheet.
    // https://quickparts.com/wp-content/uploads/2024/05/Aluminum-6061.pdf
    Material {
        names: &["aluminium_6061", "aluminum_6061"],
        density: 2.70,
    },
    // As above.
    // https://quickparts.com/wp-content/uploads/2024/05/Aluminum-7075.pdf
    Material {
        names: &["aluminium_7075", "aluminum_7075"],
        density: 2.81,
    },
    // AZoM, ASTM A36 mild/low carbon steel.
    // https://www.azom.com/article.aspx?ArticleID=6117
    Material {
        names: &["mild_steel", "steel_a36"],
        density: 7.85,
    },
    // Swiss Steel, data sheet of 1.4301.
    // https://www.swisssteel-group.com/content-media/documents/Data-Sheets/Stainless-Steel/Datenblatt_4301_UK.pdf
    Material {
        names: &["stainless_steel_304", "steel_1.4301"],
        density: 7.90,
    },
    // thyssenkrupp Materials (UK), data sheet of 1.4401.
    // https://ucpcdn.thyssenkrupp.com/_legacy/UCPthyssenkruppBAMXUK/assets.files/material-data-sheets/stainless-steel/stainless-steel-1.4401-316.pdf
    Material {
        names: &["stainless_steel_316", "steel_1.4401"],
        density: 8.00,
    },
    // Kyocera SGS, data sheet of Ti-6Al-4V. Other producers give up to 4.47.
    // https://kyocera-sgstool.co.uk/titanium-resources/titanium-information-everything-you-need-to-know/ti-6al-4v-grade-5-titanium-alloy-data-sheet/
    Material {
        names: &["titanium_ti6al4v", "titanium_grade_5"],
        density: 4.43,
    },
    // Copper Development Association: 0.322 lb/in³, specific gravity 8.91.
    // https://alloys.copper.org/alloy/C11000
    Material {
        names: &["copper_c11000"],
        density: 8.91,
    },
    // Copper Development Association: 0.307 lb/in³, specific gravity 8.5.
    // https://alloys.copper.org/alloy/C36000
    Material {
        names: &["brass_c36000"],
        density: 8.50,
    },
    // NatureWorks, data sheet of Ingeo 4043D.
    // https://cdn.shopify.com/s/files/1/1223/5992/files/PLA_4043D_TDS.pdf
    Material {
        names: &["pla"],
        density: 1.24,
    },
    // Eastman, data sheet of Eastar 6763.
    // https://protolabs.com/media/pzub5tfo/eastar-6763.pdf
    Material {
        names: &["petg"],
        density: 1.27,
    },
    // The middle of the 1.04 to 1.06 in the data sheet of an ABS filament.
    // https://cdn.shopify.com/s/files/1/0811/4978/8498/files/ABS_Technical_Data_Sheet.pdf
    Material {
        names: &["abs"],
        density: 1.05,
    },
    // Data sheet of Delrin 500P, an acetal homopolymer.
    // https://protolabs.com/media/1022598/delrin-500p_nc010.pdf
    Material {
        names: &["pom_homopolymer"],
        density: 1.42,
    },
];

/// The density of a material in g/cm³, if it is known. Case does not matter,
/// and a space or `-` is the same as `_`.
#[must_use]
pub fn density(material: &str) -> Option<f64> {
    let name = material.trim().to_lowercase().replace([' ', '-'], "_");
    MATERIALS
        .iter()
        .find(|material| material.names.contains(&name.as_str()))
        .map(|material| material.density)
}

/// The names that [`density`] knows, without other spellings.
pub fn known() -> impl Iterator<Item = &'static str> {
    MATERIALS.iter().map(|material| material.names[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_normal() {
        let mut names: Vec<_> = MATERIALS.iter().flat_map(|m| m.names).collect();
        let count = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), count);
        for name in names {
            assert!(density(name).is_some(), "{name}");
            assert_eq!(density(&name.to_uppercase()), density(name));
        }
    }

    #[test]
    fn a_family_of_materials_has_no_density() {
        for name in ["steel", "aluminium", "titanium", "brass", "6061", ""] {
            assert_eq!(density(name), None, "{name}");
        }
        assert_eq!(density(" Aluminium 6061"), Some(2.70));
    }
}
