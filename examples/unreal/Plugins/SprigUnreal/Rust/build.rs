//! Writes the C++ half of Ferreal's glue into the plugin's module (../Source/SprigUnreal).

fn main() {
    ferreal_build::Module::new("SprigUnreal")
        .output("../Source/SprigUnreal")
        .run();
}
