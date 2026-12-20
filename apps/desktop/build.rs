fn main() {
    println!("cargo:rerun-if-changed=assets/app/snob.rc");
    println!("cargo:rerun-if-changed=assets/app/snob.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("assets/app/snob.rc", embed_resource::NONE)
            .manifest_required()
            .unwrap();
    }
}
