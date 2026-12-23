//! `shale-source-netbox`: the helper of the NetBox add-on (EXT-001, NBX-001). The host starts it with stdio pipes and speaks the Shale
//! Source Protocol with it; everything else is the library's.

fn main() {
    shale_addon_netbox::server::serve(std::io::stdin(), std::io::stdout());
}
