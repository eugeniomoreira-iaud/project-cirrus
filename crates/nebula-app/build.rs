fn main() {
    // The exe's own icon: the taskbar, Start menu and shortcuts show it.
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=assets/nebula.ico");
        winresource::WindowsResource::new()
            .set_icon("assets/nebula.ico")
            .compile()
            .expect("embed the Windows icon");
    }
}
