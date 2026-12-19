// Puts the icon in the exe itself: taskbars and docks that replace Explorer's read it from the file.
fn main() {
    embed_resource::compile("app.rc", embed_resource::NONE);
}
