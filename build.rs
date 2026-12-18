fn main() {
    #[cfg(target_os = "windows")]
    {
        let mut res = winres::WindowsResource::new();
        res.set_manifest_file("assets/zoneflow.manifest");
        if std::path::Path::new("assets/zoneflow.ico").exists() {
            res.set_icon_with_id("assets/zoneflow.ico", "1");
        }
        if std::path::Path::new("assets/zoneflow-tray-white.ico").exists() {
            res.set_icon_with_id("assets/zoneflow-tray-white.ico", "2");
        }
        if std::path::Path::new("assets/zoneflow-tray-black.ico").exists() {
            res.set_icon_with_id("assets/zoneflow-tray-black.ico", "3");
        }
        res.set("ProductName", "ZoneFlow");
        res.set("FileDescription", "ZoneFlow Window Zone Manager");
        res.set("CompanyName", "Disame");
        res.set("OriginalFilename", "ZoneFlow.exe");
        res.set("InternalName", "ZoneFlow");
        res.set("LegalCopyright", "Copyright (c) Disame");
        if let Err(e) = res.compile() {
            println!("cargo:warning=winres compile skipped: {e}");
        }
    }
    println!("cargo:rerun-if-changed=assets/zoneflow.manifest");
    println!("cargo:rerun-if-changed=assets/zoneflow.ico");
    println!("cargo:rerun-if-changed=assets/zoneflow-tray-white.ico");
    println!("cargo:rerun-if-changed=assets/zoneflow-tray-black.ico");
}
