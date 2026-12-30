fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=assets/app.ico");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/app.ico");
        res.set("ProductName", "Bluetooth Battery Widget");
        res.set("FileDescription", "Bluetooth Battery Widget");
        res.set("OriginalFilename", "BluetoothBatteryWidget.exe");
        res.set("FileVersion", "1.1.2.0");
        res.set("ProductVersion", "1.1.2.0");
        if let Err(e) = res.compile() {
            println!("cargo:warning=嵌入 exe 图标资源失败: {}", e);
        }
    }
}
