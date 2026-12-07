//! No Windows, embute o ícone e os dados de versão no executável.

fn main() {
    println!("cargo:rerun-if-changed=icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("icon.ico")
        .set("ProductName", "PKG2PS4")
        .set("FileDescription", "PKG2PS4")
        .set("LegalCopyright", "MIT");
    if let Err(err) = res.compile() {
        panic!("falha ao embutir o ícone do Windows: {err}");
    }
}
