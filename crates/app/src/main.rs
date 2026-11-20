//! Desktop preview entry point (402x874 mobile-first phone viewport on macOS).

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    use hackstem_app::state::embedded_translations;
    use hackstem_app::ui::theme::embedded_theme_tokens;
    use nsh_core::element::Root;
    use nsh_platform_macos as platform;

    env_logger::init();
    let root = Root::of::<hackstem_app::App>()
        .app_id("org.hackstem.fieldsafety")
        .tokens(embedded_theme_tokens())
        .translations(embedded_translations());
    platform::run_app(
        platform::AppSource::Rust(root),
        platform::AppOptions {
            title: "Field Safety Assistant".into(),
            app_id: "org.hackstem.fieldsafety".into(),
            size: (402, 874),
            ..Default::default()
        },
    )
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("Use `nsh run --target ios|android|macos` or `cargo test` to run this app.");
}
