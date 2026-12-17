fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        slint_build::compile("../ui/main.slint")
            .expect("compile the Rust application's declarative UI");
    }
}
