fn main() {
    println!("cargo:rerun-if-changed=../../packaging/windows/craterun.rc");
    println!("cargo:rerun-if-changed=../../assets/icons/icon.ico");

    #[cfg(target_os = "windows")]
    {
        embed_resource::compile("../../packaging/windows/craterun.rc", embed_resource::NONE)
            .manifest_optional()
            .unwrap();
    }
}
