//! Print exactly the discovery payload shared by stdio and HTTP. No target required.
fn main() {
    println!("{}", cavetto_dev_mcp::mcp_tools_manifest());
}
