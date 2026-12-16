fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=assets/mpc-hc.ico");
        let mut resource = winres::WindowsResource::new();
        resource
            .set_icon("assets/mpc-hc.ico")
            .set("ProductName", "MPC-HC Rust")
            .set("FileDescription", "MPC-HC Rust Media Player")
            .set("ProductVersion", env!("CARGO_PKG_VERSION"));
        resource.compile().expect("embed MPC-HC Windows resources");
    }
}
