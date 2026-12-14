//! 이 프로세스 하나에서 적용 중인 키 설정을 바꾼다. 다른 단위 시험의 전역값은 건드리지 않는다.
use tasty_platform::menu_key_equivalent::menu_key_equivalent;
use tasty_settings::{
    GeneralSettings, KeybindingSettings, LinkModifier,
    keybindings::parse::{Combo, parse_binding},
};

#[test]
fn settings_switch_menu_and_link_hints_without_rewriting_bindings() {
    assert_eq!(parse_binding("option+k").unwrap().key, "option+k");
    assert!(Combo::parse_modifiers("option").is_none());
    for (value, swapped) in [("command", false), ("option", true), ("command", false)] {
        let settings = GeneralSettings {
            mac_alt_key: value.into(),
            alt_display_style: "cmd".into(),
            option_display_style: "symbol".into(),
            ..Default::default()
        };
        tasty_settings::keybindings::apply_mac_alt_key(&settings);
        let alt = menu_key_equivalent("alt+k");
        let extra = menu_key_equivalent("extra+k");
        assert_eq!((alt.command, alt.option), (!swapped, swapped));
        assert_eq!((extra.command, extra.option), (swapped, !swapped));
        let combo = |m| tasty_key_match::link_click_combo_for(m, true).unwrap();
        assert_eq!(combo(LinkModifier::Command).alt, !swapped);
        assert_eq!(combo(LinkModifier::Alt).alt, swapped);
        assert!(
            tasty_key_match::link_click_combo_for(LinkModifier::Alt, false)
                .unwrap()
                .alt
        );
        let label = KeybindingSettings::format_display("alt+k", &settings);
        assert_eq!(
            label,
            if cfg!(target_os = "macos") && swapped {
                "⌥+K"
            } else {
                "Cmd+K"
            }
        );
        #[cfg(feature = "gui")]
        {
            use winit::keyboard::{Key, ModifiersState};
            let super_alt = cfg!(target_os = "macos") && !swapped;
            for (mods, is_alt) in [
                (ModifiersState::SUPER, super_alt),
                (ModifiersState::ALT, !super_alt),
            ] {
                let k = Key::Character("k".into());
                assert_eq!(tasty_key_match::matches_binding("alt+k", &k, mods), is_alt);
                assert_eq!(
                    tasty_key_match::matches_binding("extra+k", &k, mods),
                    !is_alt
                );
                assert!(!tasty_key_match::matches_binding("option+k", &k, mods));
            }
        }
    }
}
