use crate::types::{SettingsItemDecl, SettingsPageContribute};

pub(super) fn validate_settings_item_variant(
    page: &SettingsPageContribute,
    id: &str,
    item: &SettingsItemDecl,
) -> anyhow::Result<()> {
    match item {
        SettingsItemDecl::FontOverride { .. }
        | SettingsItemDecl::Toggle { .. }
        | SettingsItemDecl::Group { .. } => {}
        SettingsItemDecl::Text {
            default,
            default_key,
            storage_key,
            editable,
            ..
        } => {
            if default.is_empty() && default_key.as_deref().is_none_or(str::is_empty) {
                anyhow::bail!(
                    "contributes.settings_pages '{}' item '{}': text needs default or default_key",
                    page.id,
                    id
                );
            }
            if *editable && storage_key.is_none() {
                anyhow::bail!(
                    "contributes.settings_pages '{}' item '{}': editable text needs storage_key",
                    page.id,
                    id
                );
            }
        }
        SettingsItemDecl::Select {
            options, default, ..
        } => {
            if !options.iter().any(|o| &o.value == default) {
                anyhow::bail!(
                    "contributes.settings_pages '{}' item '{}': select default '{}' is not among options",
                    page.id,
                    id,
                    default
                );
            }
        }
        SettingsItemDecl::Number {
            default,
            min,
            max,
            integer,
            ..
        } => {
            use crate::settings_rule::cmp_declared;
            use std::cmp::Ordering::{Greater, Less};
            for (field, value) in [("default", Some(*default)), ("min", *min), ("max", *max)] {
                if !integer && value.is_some_and(|number| !number.value().is_finite()) {
                    anyhow::bail!(
                        "contributes.settings_pages '{}' item '{}': number {} must be finite",
                        page.id,
                        id,
                        field
                    );
                }
            }
            if let (Some(mn), Some(mx)) = (min, max)
                && cmp_declared(*mn, *mx, *integer) == Some(Greater)
            {
                anyhow::bail!(
                    "contributes.settings_pages '{}' item '{}': number min ({}) > max ({})",
                    page.id,
                    id,
                    mn,
                    mx
                );
            }
            if let Some(mn) = min
                && cmp_declared(*default, *mn, *integer) == Some(Less)
            {
                anyhow::bail!(
                    "contributes.settings_pages '{}' item '{}': number default ({}) < min ({})",
                    page.id,
                    id,
                    default,
                    mn
                );
            }
            if let Some(mx) = max
                && cmp_declared(*default, *mx, *integer) == Some(Greater)
            {
                anyhow::bail!(
                    "contributes.settings_pages '{}' item '{}': number default ({}) > max ({})",
                    page.id,
                    id,
                    default,
                    mx
                );
            }
            crate::settings_rule::check_integer_declaration(&page.id, id, item)?;
        }
    }
    Ok(())
}
