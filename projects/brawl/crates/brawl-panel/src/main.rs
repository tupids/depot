//! The panel of brawl, a page that runs in the browser. Everything it shows comes from the
//! server over one connection (link.rs).

mod app;
mod link;

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(app::App);
}
