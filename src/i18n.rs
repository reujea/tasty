//! 본체와 in-process CLI가 공용 번역 저장소를 사용한다.
//! plugin 프로토콜 의존성이 있는 등록 어댑터만 본체에 둔다.

use std::path::Path;

// 이유: 본체에서 쓰지 않는 항목도 공용 번역 API로 다시 노출한다.
#[allow(unused_imports)]
pub use tasty_i18n::{
    FontDecl, LanguageEntry, LoadOutcome, LoadReport, TOAST_MAX_CHARS, available_languages,
    current_language, fit_fragment, init, load_report, register_namespace, t, t_args, t_count,
    t_count_template, t_fmt, t_fmt_fit, t_fmt2, unregister_namespace,
};

pub struct BinI18nRegistrar;

impl tasty_plugin_protocol::host_port::I18nNamespaceRegistrar for BinI18nRegistrar {
    fn register(&self, namespace: &str, lang_dir: &Path) {
        register_namespace(namespace, lang_dir);
    }
    fn unregister(&self, namespace: &str) {
        unregister_namespace(namespace);
    }
}

/// 단축키 설정의 라벨을 명령 이름으로 쓸 때 끝의 구분자만 뺀다.
#[cfg(feature = "gui")]
pub(crate) fn command_label(raw: &str) -> String {
    raw.trim()
        .trim_end_matches([':', '：'])
        .trim_end()
        .to_owned()
}

#[cfg(all(test, feature = "gui"))]
#[test]
fn command_label_preserves_internal_punctuation() {
    for (raw, expected) in [
        ("Settings: New window:", "Settings: New window"),
        ("  设置：新窗口 ： ", "设置：新窗口"),
        ("No suffix", "No suffix"),
        ("", ""),
    ] {
        assert_eq!(command_label(raw), expected);
    }
}

/// 번역 저장소가 처음 고른 언어로 고정되므로 해당 시험만 별도 프로세스에서 실행한다.
#[cfg(all(test, feature = "gui"))]
pub(crate) fn in_chinese_test_process() -> bool {
    const CHILD: &str = "TASTY_TEST_ZH_LABELS";
    if std::env::var_os(CHILD).is_some() {
        init("zh-Hans");
        return true;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", std::thread::current().name().unwrap()])
        .env(CHILD, "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{stdout} {}",
        String::from_utf8_lossy(&output.stderr)
    );
    false
}
