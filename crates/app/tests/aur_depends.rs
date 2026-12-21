const PKGBUILD: &str = include_str!("../../../packaging/aur/PKGBUILD.in");

const WINDOW_LIBRARIES: [&str; 11] = [
    "gcc-libs",
    "glibc",
    "libglvnd",
    "libx11",
    "libxcb",
    "libxcursor",
    "libxi",
    "libxkbcommon",
    "libxkbcommon-x11",
    "vulkan-icd-loader",
    "wayland",
];

#[test]
fn the_aur_package_depends_on_the_window_libraries_the_binary_loads_at_run_time() {
    let depends = PKGBUILD
        .lines()
        .find(|line| line.starts_with("depends="))
        .expect("PKGBUILD.in has a depends line");
    let missing: Vec<&str> = WINDOW_LIBRARIES
        .into_iter()
        .filter(|name| !depends.contains(&format!("'{name}'")))
        .collect();
    assert!(missing.is_empty(), "depends lacks {missing:?}");
}
