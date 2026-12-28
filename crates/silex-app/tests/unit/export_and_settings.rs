//! Step 24 纯逻辑单元测试：自定义图标、改名/复制校验、外部导入与 `.mrpack` 导出文件名。

use std::path::Path;

use silex_core::instance::LoaderKind;

use crate::features::instances::core::helpers::{
    build_export_filename, infer_dir_display_name, resolve_instance_icon_path,
    validate_custom_icon_path, validate_duplicate_name, validate_external_import_form,
    validate_rename_name,
};

#[test]
fn custom_icon_validation_and_resolution_work() {
    assert_eq!(
        validate_custom_icon_path(Path::new("C:/icons/my-pack.PNG")),
        Ok("png")
    );
    assert_eq!(
        validate_custom_icon_path(Path::new("cover.webp")),
        Ok("webp")
    );
    assert_eq!(
        validate_custom_icon_path(Path::new("bad.exe")),
        Err("versions.icon_invalid_format")
    );
    assert_eq!(
        validate_custom_icon_path(Path::new("noext")),
        Err("versions.icon_invalid_format")
    );

    let inst_dir = Path::new("C:/silex/instances/demo");
    assert_eq!(resolve_instance_icon_path(inst_dir, None), None);
    assert_eq!(
        resolve_instance_icon_path(inst_dir, Some(Path::new(""))),
        None
    );
    assert_eq!(
        resolve_instance_icon_path(inst_dir, Some(Path::new("icon.png"))),
        Some(inst_dir.join("icon.png"))
    );
    let abs = Path::new("D:/custom/avatar.jpg");
    assert_eq!(
        resolve_instance_icon_path(inst_dir, Some(abs)),
        Some(abs.to_path_buf())
    );
}

#[test]
fn export_filename_sanitizes_unsafe_chars_and_uses_defaults() {
    assert_eq!(
        build_export_filename("survival-1-21-4", "1.2.0"),
        "survival-1-21-4-1.2.0.mrpack"
    );
    assert_eq!(
        build_export_filename("  my pack/dev:*?  ", "  v2 0 beta  "),
        "my-pack-dev-v2-0-beta.mrpack"
    );
    assert_eq!(build_export_filename("///", "..."), "instance-1.0.0.mrpack");
}

#[test]
fn rename_and_duplicate_validation_enforce_non_empty_and_change() {
    assert_eq!(
        validate_rename_name("Survival", "   "),
        Err("versions.rename_empty_error")
    );
    assert_eq!(
        validate_rename_name("Survival", "  Survival  "),
        Err("versions.rename_unchanged_hint")
    );
    assert_eq!(
        validate_rename_name("Survival", "  Survival Plus "),
        Ok("Survival Plus".to_owned())
    );

    assert_eq!(
        validate_duplicate_name("  "),
        Err("versions.duplicate_empty_error")
    );
    assert_eq!(
        validate_duplicate_name("  Test Copy "),
        Ok("Test Copy".to_owned())
    );
}

#[test]
fn infer_dir_display_name_handles_normal_and_root_paths() {
    assert_eq!(
        infer_dir_display_name(Path::new("C:/Games/.minecraft")),
        ".minecraft"
    );
    assert_eq!(infer_dir_display_name(Path::new("D:/Packs/ATM10")), "ATM10");
    assert_eq!(infer_dir_display_name(Path::new("")), "Imported Instance");
}

#[test]
fn external_import_form_validation_checks_required_fields() -> Result<(), &'static str> {
    let dir = Path::new("C:/Games/OldInstance");

    assert_eq!(
        validate_external_import_form(None, "Demo", "1.21.4", LoaderKind::Vanilla, "", true),
        Err("versions.import_dir_required")
    );
    assert_eq!(
        validate_external_import_form(Some(dir), "  ", "1.21.4", LoaderKind::Vanilla, "", true),
        Err("versions.import_name_required")
    );
    assert_eq!(
        validate_external_import_form(Some(dir), "Demo", "../bad", LoaderKind::Vanilla, "", true),
        Err("versions.import_mc_required")
    );
    assert_eq!(
        validate_external_import_form(Some(dir), "Demo", "1.21.4", LoaderKind::Fabric, "  ", true),
        Err("versions.import_loader_ver_required")
    );

    let req = validate_external_import_form(
        Some(dir),
        "  Migrated Fabric ",
        " 1.21.4 ",
        LoaderKind::Fabric,
        " 0.16.10 ",
        false,
    )?;
    assert_eq!(req.source_dir, dir);
    assert_eq!(req.name, "Migrated Fabric");
    assert_eq!(req.mc_version, "1.21.4");
    assert_eq!(req.loader.kind, LoaderKind::Fabric);
    assert_eq!(req.loader.version.as_deref(), Some("0.16.10"));
    assert!(!req.include_saves);
    Ok(())
}

#[test]
fn locale_and_theme_config_mappings_roundtrip() {
    use crate::infra::i18n::AppLocale;
    use crate::ui::theme::{AccentId, SilexThemeMode, WindowBackdropMode};
    use gpui_kit::WindowAppearance;

    for locale in AppLocale::all() {
        assert_eq!(AppLocale::from_code(locale.code()), Some(*locale));
    }
    assert_eq!(AppLocale::from_code("zh_cn"), Some(AppLocale::ZhCn));
    assert_eq!(AppLocale::from_code("unknown"), None);

    for mode in [SilexThemeMode::Dark, SilexThemeMode::Light] {
        assert_eq!(SilexThemeMode::from_config(mode.to_config()), mode);
    }
    assert_eq!(
        SilexThemeMode::from_window_appearance(WindowAppearance::Dark),
        SilexThemeMode::Dark
    );
    assert_eq!(
        SilexThemeMode::from_window_appearance(WindowAppearance::VibrantLight),
        SilexThemeMode::Light
    );

    for accent in AccentId::all() {
        assert_eq!(AccentId::from_id(accent.id()), *accent);
    }
    for backdrop in WindowBackdropMode::all() {
        assert_eq!(
            WindowBackdropMode::from_config(backdrop.to_config()),
            *backdrop
        );
    }
}
