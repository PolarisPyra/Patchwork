//! Embeds `assets/logo.ico` in the Windows exe as icon resource 1, which GPUI loads for the
//! window and taskbar icon and Explorer shows for the exe, the exe's version details, and its
//! manifest ([`MANIFEST`]). Other targets skip it.
//!
//! `assets/logo.ico` is made from `assets/logo.png`; after changing the logo, regenerate it from
//! the repo root with:
//!
//! ```sh
//! magick assets/logo.png -define icon:auto-resize=256,128,64,48,32,24,16 assets/logo.ico
//! ```

use std::env;
use std::error::Error;
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn Error>> {
    // Without one of these, cargo runs this again whenever any file of the crate changes.
    println!("cargo:rerun-if-changed=build.rs");
    // Keep portable packages compatible with older glibc. Native builds may opt
    // into RELR on systems with glibc 2.36+ and a compatible linker.
    if env::var("CARGO_CFG_TARGET_OS")? == "linux" && env::var("CARGO_CFG_TARGET_ENV")? == "gnu" {
        println!("cargo:rustc-link-arg=-Wl,-O1,--as-needed");
        println!("cargo:rerun-if-env-changed=PATCHWORK_RELR");
        if env::var("PATCHWORK_RELR").as_deref() == Ok("1") {
            println!("cargo:rustc-link-arg=-Wl,-z,pack-relative-relocs");
        }
    }
    if env::var("CARGO_CFG_TARGET_OS")? != "windows" {
        return Ok(());
    }
    let icon = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?).join("../../assets/logo.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    let icon = icon.display().to_string().replace('\\', "/");
    let out = PathBuf::from(env::var("OUT_DIR")?);
    let rc = out.join("patchwork.rc");
    let manifest = out.join("patchwork.manifest");
    fs::write(&manifest, MANIFEST)?;
    let manifest = manifest.display().to_string().replace('\\', "/");
    // Explorer and security software read who made the exe and which version it is from here.
    let version = env::var("CARGO_PKG_VERSION")?;
    // VERSIONINFO holds four numbers, so a nightly's prerelease part stays in the strings only.
    let core = version
        .split_once('-')
        .map_or(version.as_str(), |(core, _)| core);
    let numbers = core.replace('.', ",");
    fs::write(
        &rc,
        format!(
            r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "ProductName", "Patchwork"
      VALUE "FileDescription", "Patchwork"
      VALUE "InternalName", "patchwork"
      VALUE "OriginalFilename", "patchwork.exe"
      VALUE "FileVersion", "{version}"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
LANGUAGE 0, 0
1 24 "{manifest}"
"#
        ),
    )?;
    embed_resource::compile(&rc, embed_resource::NONE)
        .manifest_required()
        .map_err(|err| err.to_string())?;
    Ok(())
}

/// The exe's manifest (resource type 24): GPUI's own, which GPUI embeds as well, with long paths
/// allowed, so a path past 260 characters, as a worktree's deep `node_modules` has, works where
/// Windows has them turned on. Windows reads the manifest named 1 in the neutral language
/// first, and GPUI's is in the build machine's language: two in the same one would not link.
/// The rest follows GPUI's, so the window keeps its DPI handling and controls.
const MANIFEST: &str = r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
    <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
        <security>
            <requestedPrivileges>
                <requestedExecutionLevel level="asInvoker" uiAccess="false" />
            </requestedPrivileges>
        </security>
    </trustInfo>
    <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
        <application>
            <!-- Windows 10 -->
            <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}" />
        </application>
    </compatibility>
    <application xmlns="urn:schemas-microsoft-com:asm.v3">
        <windowsSettings>
            <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
            <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
            <heapType xmlns="http://schemas.microsoft.com/SMI/2020/WindowsSettings">SegmentHeap</heapType>
            <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
        </windowsSettings>
    </application>
    <dependency>
        <dependentAssembly>
            <assemblyIdentity
                type='win32'
                name='Microsoft.Windows.Common-Controls'
                version='6.0.0.0'
                processorArchitecture='*'
                publicKeyToken='6595b64144ccf1df'
            />
        </dependentAssembly>
    </dependency>
</assembly>
"#;
