fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico")
            .set("ProductName", "ACR Mods Manager")
            .set("FileDescription", "ACR Mods Manager")
            .set("CompanyName", "ACR Mods Manager contributors")
            .set("LegalCopyright", "Copyright (c) 2026 ACR Mods Manager contributors. MIT License.")
            .set("InternalName", "acr-mods-manager")
            .set("OriginalFilename", "acr-mods-manager.exe")
            .set("Comments", env!("CARGO_PKG_DESCRIPTION"));
        res.compile().expect("embedding the exe icon");
    }
}
