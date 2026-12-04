use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::path::Path;

use toml::Value;

include!("language_registry.rs");

struct RegisteredLanguage {
    variant: &'static str,
    config_name: &'static str,
    file_name: &'static str,
    translations: BTreeMap<String, String>,
    is_default: bool,
}

fn main() {
    println!("cargo:rerun-if-changed=src/text/build.rs");
    println!("cargo:rerun-if-changed=src/text/language_registry.rs");

    let languages = load_languages();
    validate_languages(&languages);
    write_macro(&languages);
}

fn load_languages() -> Vec<RegisteredLanguage> {
    macro_rules! load_language {
        ($variant:ident, $name:literal, $file:literal, default) => {
            load_registered_language(stringify!($variant), $name, $file, true)
        };
        ($variant:ident, $name:literal, $file:literal, translated) => {
            load_registered_language(stringify!($variant), $name, $file, false)
        };
    }

    Vec::from(for_each_language!(load_language))
}

fn load_registered_language(
    variant: &'static str,
    config_name: &'static str,
    file_name: &'static str,
    is_default: bool,
) -> RegisteredLanguage {
    let path = Path::new("src/text/languages").join(file_name);
    println!("cargo:rerun-if-changed={}", path.display());
    let source = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
    RegisteredLanguage {
        variant,
        config_name,
        file_name,
        translations: parse_translations(config_name, &source),
        is_default,
    }
}

fn validate_languages(languages: &[RegisteredLanguage]) {
    let mut variants = BTreeSet::new();
    let mut config_names = BTreeSet::new();
    let mut file_names = BTreeSet::new();
    for language in languages {
        assert!(
            variants.insert(language.variant),
            "duplicate language variant '{}'",
            language.variant
        );
        assert!(
            config_names.insert(language.config_name),
            "duplicate language config name '{}'",
            language.config_name
        );
        assert!(
            file_names.insert(language.file_name),
            "duplicate language file '{}'",
            language.file_name
        );
    }
    let defaults = languages
        .iter()
        .filter(|language| language.is_default)
        .collect::<Vec<_>>();
    assert_eq!(
        defaults.len(),
        1,
        "language registry must contain exactly one default language"
    );
    let default = defaults[0];

    for language in languages {
        for key in language.translations.keys() {
            assert!(
                default.translations.contains_key(key),
                "{} contains unknown translation key '{key}'",
                language.config_name
            );
        }
    }

    for key in default.translations.keys() {
        let expected = placeholder_count(&default.translations[key], default.config_name, key);
        for language in languages {
            let template = language
                .translations
                .get(key)
                .unwrap_or(&default.translations[key]);
            assert_eq!(
                placeholder_count(template, language.config_name, key),
                expected,
                "translation placeholder count differs for key '{key}' in {}",
                language.config_name
            );
        }
    }
}

fn write_macro(languages: &[RegisteredLanguage]) {
    let default = languages
        .iter()
        .find(|language| language.is_default)
        .expect("language registry must contain a default language");
    let out_dir = env::var_os("OUT_DIR").expect("Cargo must set OUT_DIR");
    fs::write(
        Path::new(&out_dir).join("text_macro.rs"),
        generate_macro(languages, default),
    )
    .expect("failed to write generated text macro");
}

fn parse_translations(language: &str, source: &str) -> BTreeMap<String, String> {
    let value: Value = toml::from_str(source)
        .unwrap_or_else(|error| panic!("{language} translations are invalid TOML: {error}"));
    let table = value
        .as_table()
        .unwrap_or_else(|| panic!("{language} translations must be a flat TOML table"));
    let mut translations = BTreeMap::new();
    for (key, value) in table {
        assert!(!key.trim().is_empty(), "{language} contains an empty key");
        let text = value
            .as_str()
            .unwrap_or_else(|| panic!("{language} key '{key}' must be a string"));
        assert!(
            !text.trim().is_empty(),
            "{language} key '{key}' must not be empty"
        );
        placeholder_count(text, language, key);
        translations.insert(key.clone(), text.to_string());
    }
    translations
}

fn placeholder_count(template: &str, language: &str, key: &str) -> usize {
    let mut indexes = Vec::new();
    let mut position = 0;
    let bytes = template.as_bytes();
    while position < bytes.len() {
        match bytes[position] {
            b'{' => {
                let start = position + 1;
                let end = template[start..]
                    .find('}')
                    .map(|offset| start + offset)
                    .unwrap_or_else(|| {
                        panic!("{language} key '{key}' has an unclosed placeholder")
                    });
                let field = &template[start..end];
                let index = field.parse::<usize>().unwrap_or_else(|_| {
                    panic!("{language} key '{key}' has non-positional placeholder '{{{field}}}'")
                });
                indexes.push(index);
                position = end + 1;
            }
            b'}' => panic!("{language} key '{key}' has an unmatched '}}'"),
            _ => position += 1,
        }
    }
    indexes.sort_unstable();
    indexes.dedup();
    let count = indexes.len();
    assert_eq!(
        indexes,
        (0..count).collect::<Vec<_>>(),
        "{language} key '{key}' placeholders must begin at 0 and be contiguous"
    );
    count
}

fn generate_macro(languages: &[RegisteredLanguage], default: &RegisteredLanguage) -> String {
    let language_type = generate_language_type(languages);
    let mut generated = String::from("macro_rules! text {\n");
    for (key, default_template) in &default.translations {
        let placeholder_count = placeholder_count(default_template, default.config_name, key);
        generated.push_str("    (\"");
        generated.push_str(key);
        generated.push('"');
        for index in 0..placeholder_count {
            generated.push_str(&format!(", $arg{index}:expr"));
        }
        generated.push_str(") => {{\n");
        for index in 0..placeholder_count {
            generated.push_str(&format!(
                "        let __text_arg{index} = &($arg{index});\n"
            ));
        }
        generated.push_str(
            "        match $crate::runtime::config::ManagerConfig::get_or_init().i18n.language {\n",
        );
        for language in languages {
            let template = language.translations.get(key).unwrap_or(default_template);
            generated.push_str(&format!(
                "            $crate::text::SupportedLanguage::{} => ",
                language.variant
            ));
            if placeholder_count == 0 {
                generated.push_str(&format!("{template:?},\n"));
            } else {
                generated.push_str(&format!("format!({template:?}"));
                for index in 0..placeholder_count {
                    generated.push_str(&format!(", __text_arg{index}"));
                }
                generated.push_str("),\n");
            }
        }
        generated.push_str("        }\n    }};\n");
    }
    generated.push_str("}\n");
    let exported = generated.replacen(
        "macro_rules! text",
        "#[macro_export]\nmacro_rules! __text",
        1,
    );
    format!("{language_type}{generated}{exported}")
}

fn generate_language_type(languages: &[RegisteredLanguage]) -> String {
    let variants = languages
        .iter()
        .map(|language| format!("    {},\n", language.variant))
        .collect::<String>();
    let registrations = languages
        .iter()
        .map(|language| {
            format!(
                "    ({:?}, SupportedLanguage::{}),\n",
                language.config_name, language.variant
            )
        })
        .collect::<String>();
    let names = languages
        .iter()
        .map(|language| language.config_name)
        .collect::<Vec<_>>()
        .join(" / ");

    format!(
        r#"
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SupportedLanguage {{
{variants}}}

const SUPPORTED_LANGUAGES: &[(&str, SupportedLanguage)] = &[
{registrations}];

impl SupportedLanguage {{
    pub fn from_config_name(config_name: &str) -> Result<Self, String> {{
        let config_name = config_name.trim();
        SUPPORTED_LANGUAGES
            .iter()
            .find_map(|(name, language)| (*name == config_name).then_some(*language))
            .ok_or_else(|| format!(
                "'{{config_name}}' is not a supported language. Expected one of: {names}."
            ))
    }}

    pub fn to_config_name(self) -> &'static str {{
        SUPPORTED_LANGUAGES
            .iter()
            .find_map(|(name, language)| (*language == self).then_some(*name))
            .expect("every supported language must have a config name")
    }}
}}
"#
    )
}
