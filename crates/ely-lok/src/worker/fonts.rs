//! Windows' old GB2312 names in Chinese documents.

use std::{env, fs, io, path::Path};

use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DEFAULT_CHARSET, DeleteDC, EnumFontFamiliesExW, LOGFONTW, TEXTMETRICW,
};

/// A per-worker layer, before Windows and the user's own settings.
pub(super) fn configure(install: &Path) -> io::Result<()> {
    const LAYERS: &str = "CONFIGURATION_LAYERS";
    if env::var_os(LAYERS).is_some() {
        return Ok(());
    }
    let Some(xml) = replacements(&families()?) else {
        return Ok(());
    };
    let ini = fs::read_to_string(install.join("fundamental.ini"))?;
    let (base, rest) = ini
        .lines()
        .find_map(|line| line.strip_prefix("CONFIGURATION_LAYERS="))
        .and_then(|layers| layers.split_once(" winreg:LOCAL_MACHINE"))
        .ok_or_else(|| io::Error::other("unknown Windows configuration layers"))?;

    // The launcher gives each engine a private temp directory.
    let dir = env::temp_dir().join("ely-fonts");
    fs::create_dir(&dir)?;
    fs::write(dir.join("fonts.xcd"), xml)?;
    let url = crate::ipc::file_url_of(&dir);
    let layers = format!("{base} xcsxcu:{url} winreg:LOCAL_MACHINE{rest}");
    // Windows allows environment changes. Only this process loads the kit.
    unsafe { env::set_var(LAYERS, layers) };
    Ok(())
}

/// VCL tries its generic CJK list before conditional replacements.
/// Only force a pair if the actual legacy family is absent.
fn replacements(families: &[String]) -> Option<String> {
    let installed = |name: &str| {
        families
            .iter()
            .any(|family| family.eq_ignore_ascii_case(name))
    };
    let mut pairs = String::new();
    for (local, english) in [("仿宋", "FangSong"), ("楷体", "KaiTi")] {
        let legacy = [format!("{local}_GB2312"), format!("{english}_GB2312")];
        if legacy.iter().any(|name| installed(name)) || !(installed(local) || installed(english)) {
            continue;
        }
        for name in legacy {
            pairs.push_str(&format!(
                r#"<node oor:name="Ely{name}" oor:op="replace">
                    <prop oor:name="ReplaceFont"><value>{name}</value></prop>
                    <prop oor:name="SubstituteFont"><value>{english}</value></prop>
                    <prop oor:name="Always"><value>true</value></prop>
                </node>"#
            ));
        }
    }
    (!pairs.is_empty()).then(|| {
        format!(
            r#"<oor:data xmlns:oor="http://openoffice.org/2001/registry">
            <oor:component-data oor:package="org.openoffice.Office" oor:name="Common">
                <node oor:name="Font"><node oor:name="Substitution">
                    <prop oor:name="Replacement"><value>true</value></prop>
                    <node oor:name="FontPairs">{pairs}</node>
                </node></node>
            </oor:component-data>
        </oor:data>"#
        )
    })
}

/// Enumerate physical families: probing a name can resolve a Windows alias.
fn families() -> io::Result<Vec<String>> {
    unsafe extern "system" fn collect(
        font: *const LOGFONTW,
        _: *const TEXTMETRICW,
        _: u32,
        data: isize,
    ) -> i32 {
        // GDI calls back synchronously with the caller's vector.
        let names = unsafe { &mut *(data as *mut Vec<String>) };
        let face = unsafe { &(*font).lfFaceName };
        let end = face.iter().position(|&c| c == 0).unwrap_or(face.len());
        names.push(String::from_utf16_lossy(&face[..end]));
        1
    }

    let dc = unsafe { CreateCompatibleDC(std::ptr::null_mut()) };
    if dc.is_null() {
        return Err(io::Error::last_os_error());
    }
    let filter = LOGFONTW {
        lfCharSet: DEFAULT_CHARSET,
        ..Default::default()
    };
    let mut names = Vec::new();
    unsafe {
        EnumFontFamiliesExW(dc, &filter, Some(collect), (&raw mut names) as isize, 0);
        DeleteDC(dc);
    }
    Ok(names)
}
