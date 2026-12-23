//! `Info.plist` generation for native macOS `.app` bundles (`LLP 1252` D1/D3).

use crate::MacosAppConfig;
use exact_apple_tool::build::native_views::local::Packages;
use exact_apple_tool::build::xml_escape;
use std::fmt::Write;

fn string_entry(xml: &mut String, key: &str, value: &str) {
    let key = xml_escape(key);
    let value = xml_escape(value);
    writeln!(xml, "  <key>{key}</key>\n  <string>{value}</string>").unwrap();
}

/// Render a well-formed Apple XML `Info.plist` for `config`.
pub fn render_info_plist(config: &MacosAppConfig) -> Result<String, String> {
    render_info_plist_with_fonts(config, false)
}

/// Render `Info.plist`, optionally advertising bundled `Resources/assets/fonts` via
/// `ATSApplicationFontsPath` (`LLP 1019`, `LLP 1252` Slice 1c).
pub fn render_info_plist_with_fonts(
    config: &MacosAppConfig,
    has_bundled_fonts: bool,
) -> Result<String, String> {
    render(config, has_bundled_fonts, "")
}

/// Root menu attributes are literals. Stamp each bundle, including clones of
/// the cached development host, without changing the host executable.
pub(crate) fn render_plan_plist(
    config: &MacosAppConfig,
    has_bundled_fonts: bool,
    plan: &exact_plan::Plan,
    packages: &Packages,
    digest: Option<&str>,
) -> Result<String, String> {
    use exact_plan::BindingKind::Prop;
    use exact_schema::PropId;
    let mut menus = String::new();
    if let Some(digest) = digest {
        let key = "ExactPlanSHA256";
        writeln!(menus, "  <key>{key}</key><string>{digest}</string>").unwrap();
    }
    if !packages.callbacks.is_empty() {
        menus.push_str("  <key>ExactAuthenticationSchemes</key><array>\n");
        for scheme in &packages.callbacks {
            writeln!(menus, "    <string>{}</string>", xml_escape(scheme)).unwrap();
        }
        menus.push_str("  </array>\n");
    }
    for (name, value) in &packages.purposes {
        string_entry(&mut menus, name, value);
    }
    for binding in plan.bindings.iter().filter(|b| b.kind == Prop) {
        let key = match PropId::from_wire(binding.id) {
            Some(PropId::MenuKeys) => "ExactMenuKeys",
            Some(PropId::MenuRemove) => "ExactMenuRemove",
            _ => continue,
        };
        let value = exact_apple_tool::selection::literal_string(plan, binding.expr)
            .ok_or_else(|| format!("{key} requires a literal"))?;
        if !value.is_empty() {
            string_entry(&mut menus, key, value);
        }
    }
    render(config, has_bundled_fonts, &menus)
}

fn render(config: &MacosAppConfig, has_bundled_fonts: bool, menus: &str) -> Result<String, String> {
    config.validate()?;
    let mut xml = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
"#,
    );
    for (key, value) in [
        ("CFBundleDevelopmentRegion", config.lang.as_str()),
        ("CFBundleDisplayName", &config.name),
        ("CFBundleExecutable", &config.executable_name()),
        ("CFBundleIdentifier", &config.bundle_id),
        ("CFBundleInfoDictionaryVersion", "6.0"),
        ("CFBundleName", &config.name),
        ("CFBundlePackageType", "APPL"),
        ("CFBundleShortVersionString", &config.version),
        ("CFBundleVersion", &config.build_number),
        ("LSMinimumSystemVersion", &config.minimum_os),
    ] {
        string_entry(&mut xml, key, value);
    }
    xml.push_str("  <key>NSHighResolutionCapable</key>\n  <true/>\n");
    string_entry(&mut xml, "NSPrincipalClass", "NSApplication");
    let flag = |xml: &mut String, key: &str, enabled, pad: &str| {
        if enabled {
            writeln!(xml, "{pad}<key>{key}</key>\n{pad}<true/>").unwrap();
        }
    };
    flag(&mut xml, "LSUIElement", config.accessory, "  ");
    let otp = "NSAutoFillRequiresTextContentTypeForOneTimeCodeOnMac";
    flag(&mut xml, otp, config.explicit_otp_autofill, "  ");
    if has_bundled_fonts {
        string_entry(&mut xml, "ATSApplicationFontsPath", "assets/fonts");
    }
    let titles = crate::menu_titles::for_language(&config.lang);
    if !titles.is_empty() {
        xml.push_str("  <key>ExactMenuTitles</key>\n  <dict>\n");
        for (name, title) in titles {
            string_entry(&mut xml, name, title);
        }
        xml.push_str("  </dict>\n");
    }
    if let Some(workspace) = &config.workspace {
        let json = serde_json::to_string(workspace).map_err(|e| e.to_string())?;
        string_entry(&mut xml, "ExactWorkspace", &json);
        xml.push_str(
            r#"  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeName</key>
      <string>UTF-8 Text</string>
      <key>CFBundleTypeRole</key>
      <string>Editor</string>
      <key>LSHandlerRank</key>
      <string>Alternate</string>
      <key>NSDocumentClass</key>
      <string>ExactTextDocument</string>
      <key>LSItemContentTypes</key>
      <array><string>public.plain-text</string><string>net.daringfireball.markdown</string></array>
    </dict>
  </array>
"#,
        );
    }
    if !config.url_schemes.is_empty() {
        xml.push_str("  <key>CFBundleURLTypes</key>\n  <array>\n    <dict>\n      <key>CFBundleURLName</key>\n      <string>");
        xml.push_str(&xml_escape(&config.bundle_id));
        xml.push_str("</string>\n      <key>CFBundleURLSchemes</key>\n      <array>\n");
        for scheme in &config.url_schemes {
            writeln!(xml, "        <string>{}</string>", xml_escape(scheme)).unwrap();
        }
        xml.push_str("      </array>\n    </dict>\n  </array>\n");
    }
    xml.push_str(menus);
    string_entry(&mut xml, "ExactStartURL", &config.start_url);
    xml.push_str("  <key>ExactWindow</key>\n  <dict>\n");
    let window = &config.window;
    flag(&mut xml, "keepRunning", window.keep_running, "    ");
    flag(&mut xml, "compactToolbar", window.compact_toolbar, "    ");
    for (key, value) in window.dimensions() {
        writeln!(xml, "    <key>{key}</key>\n    <real>{value}</real>").unwrap();
    }
    xml.push_str("  </dict>\n</dict>\n</plist>\n");
    Ok(xml)
}

pub(crate) fn module_entitlements(packages: &Packages) -> String {
    let mut xml =
        String::from(r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>"#);
    for (usage, name) in [
        ("NSCameraUsageDescription", "camera"),
        ("NSMicrophoneUsageDescription", "audio-input"),
    ] {
        if packages.purposes.contains_key(usage) {
            write!(xml, "<key>com.apple.security.device.{name}</key><true/>").unwrap();
        }
    }
    if packages.apple_sign_in {
        xml.push_str(
            "<key>com.apple.developer.applesignin</key><array><string>Default</string></array>",
        );
    }
    xml.push_str("</dict></plist>");
    xml
}
