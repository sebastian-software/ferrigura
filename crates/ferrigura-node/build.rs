fn main() {
    println!("cargo::rustc-check-cfg=cfg(ferrigura_node_test_panics)");
    napi_build::setup();
}
