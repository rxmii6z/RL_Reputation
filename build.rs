// Intègre l'icône et les infos de version dans l'exe Windows.
fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico")
            .set("ProductName", "RL_Reputation")
            .set("FileDescription", "RL_Reputation")
            .set("CompanyName", "remi_bsod")
            .set("LegalCopyright", "Copyright (C) 2026 remi_bsod - GPL-3.0");
        if let Err(e) = res.compile() {
            println!("cargo:warning=icône non intégrée : {e}");
        }
    }
}
