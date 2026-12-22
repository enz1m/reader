use enzui_iced_core::localization::{CatalogBuilder, Locale, Localizer, preferred_locales};

include!(concat!(env!("OUT_DIR"), "/embedded_locales.rs"));

pub(crate) fn localizer() -> Localizer {
    let mut catalog = CatalogBuilder::new();
    for (locale, resource) in EMBEDDED_LOCALES {
        if locale == "en-US" {
            catalog
                .add_resource(locale, resource)
                .expect("valid English catalog");
        } else if let Err(error) = catalog.add_resource(locale, resource) {
            eprintln!("warning: skipping invalid locale {locale:?}: {error}");
        }
    }
    Localizer::new(catalog.build(), preferred_locales(), Locale::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn german_catalog_translates_library_and_sidebar_ui() {
        let mut catalog = CatalogBuilder::new();
        for (locale, resource) in EMBEDDED_LOCALES {
            catalog
                .add_resource(locale, resource)
                .expect("valid locale");
        }
        let de = Localizer::new(
            catalog.build(),
            vec!["de".parse().expect("de locale")],
            Locale::default(),
        );
        de.scope(|| {
            assert_eq!(
                crate::actions::translated_label("Your library is empty"),
                "Ihre Bibliothek ist leer"
            );
            assert_eq!(crate::actions::translated_label("Library"), "Bibliothek");
            assert_eq!(
                crate::actions::translated_label("No Document"),
                "Kein Dokument"
            );
            assert_eq!(
                crate::actions::translated_label("Open File"),
                "Datei öffnen"
            );
            assert_eq!(crate::actions::translated_label("Bookmarks"), "Lesezeichen");
        });
    }
}
