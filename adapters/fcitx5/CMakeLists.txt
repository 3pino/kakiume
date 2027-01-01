# fcitx5 adapter for kakiume. Build the Rust core first:
#   cargo build --release --manifest-path core/Cargo.toml
# and the editor (kakiume-tool):
#   (cd tool && npm ci && npm run build)
#   cargo build --release --manifest-path tool/src-tauri/Cargo.toml --features custom-protocol
# then: cmake -S adapters/fcitx5 -B build/fcitx5 && cmake --build build/fcitx5
cmake_minimum_required(VERSION 3.16)
project(kakiume_fcitx5 C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)
if(NOT CMAKE_BUILD_TYPE)
  set(CMAKE_BUILD_TYPE Release)
endif()

find_package(Fcitx5Core REQUIRED)
find_package(Fcitx5Utils REQUIRED)
find_package(Fcitx5Module REQUIRED COMPONENTS DBus Notifications Wayland)
# Kakiume's own candidate window (candidate_window.h).
find_package(PkgConfig REQUIRED)
pkg_check_modules(CANDIDATE_WINDOW REQUIRED IMPORTED_TARGET pangocairo wayland-client)
pkg_get_variable(WAYLAND_PROTOCOLS wayland-protocols pkgdatadir)
pkg_get_variable(WAYLAND_SCANNER wayland-scanner wayland_scanner)
find_package(PlasmaWaylandProtocols REQUIRED)
set(protocol_sources)
foreach(xml
    "${WAYLAND_PROTOCOLS}/unstable/input-method/input-method-unstable-v1.xml"
    "${WAYLAND_PROTOCOLS}/stable/viewporter/viewporter.xml"
    "${WAYLAND_PROTOCOLS}/staging/fractional-scale/fractional-scale-v1.xml"
    "${PLASMA_WAYLAND_PROTOCOLS_DIR}/shadow.xml")
  get_filename_component(protocol "${xml}" NAME_WE)
  set(header "${CMAKE_CURRENT_BINARY_DIR}/${protocol}-client-protocol.h")
  set(code "${CMAKE_CURRENT_BINARY_DIR}/${protocol}-protocol.c")
  add_custom_command(OUTPUT "${header}" "${code}"
    COMMAND "${WAYLAND_SCANNER}" client-header "${xml}" "${header}"
    COMMAND "${WAYLAND_SCANNER}" private-code "${xml}" "${code}"
    DEPENDS "${xml}" VERBATIM)
  list(APPEND protocol_sources "${header}" "${code}")
endforeach()

get_filename_component(KAKIUME_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../.." ABSOLUTE)
set(KAKIUME_CORE_DIR "${KAKIUME_ROOT}/core/target/release" CACHE PATH "Directory containing libkakiume_core.so")
find_library(KAKIUME_CORE kakiume_core PATHS "${KAKIUME_CORE_DIR}" NO_DEFAULT_PATH REQUIRED)

# Module name is "kakiume" -> kakiume.so, matching Library=kakiume in kakiume.conf.
add_library(kakiume MODULE kakiume_engine.cpp ${protocol_sources})
set_target_properties(kakiume PROPERTIES PREFIX "" BUILD_RPATH "${KAKIUME_CORE_DIR}" INSTALL_RPATH "\$ORIGIN")
target_include_directories(kakiume PRIVATE "${KAKIUME_ROOT}/include" "${CMAKE_CURRENT_BINARY_DIR}")
target_link_libraries(kakiume PRIVATE Fcitx5::Core Fcitx5::Utils Fcitx5::Module::DBus Fcitx5::Module::Notifications
  Fcitx5::Module::Wayland PkgConfig::CANDIDATE_WINDOW "${KAKIUME_CORE}")
include(GNUInstallDirs)
set(KAKIUME_TOOL "${KAKIUME_ROOT}/tool/src-tauri/target/release/kakiume-tool" CACHE FILEPATH "kakiume-tool executable to install")
# The addon starts the installed tool by absolute path (fcitx5 may not see ~/.local/bin):
# found from the addon's own location, else this prefix.
target_compile_definitions(kakiume PRIVATE KAKIUME_TOOL_PATH="${CMAKE_INSTALL_PREFIX}/${CMAKE_INSTALL_BINDIR}/kakiume-tool")

# kakiume-preview: the candidate window with the shared theme, drawn into a picture (preview.cpp).
add_executable(kakiume_preview preview.cpp)
# Installed in bin, the core next to the addon: lib/fcitx5, or Debian's multiarch folder (scripts/stage-deb.sh).
set_target_properties(kakiume_preview PROPERTIES OUTPUT_NAME kakiume-preview BUILD_RPATH "${KAKIUME_CORE_DIR}"
  INSTALL_RPATH "\$ORIGIN/../lib/fcitx5;\$ORIGIN/../lib/${CMAKE_LIBRARY_ARCHITECTURE}/fcitx5")
target_include_directories(kakiume_preview PRIVATE "${KAKIUME_ROOT}/include")
target_link_libraries(kakiume_preview PRIVATE PkgConfig::CANDIDATE_WINDOW "${KAKIUME_CORE}")

# Headless tests (in-process fcitx5 instance); they do not touch the running fcitx5.
enable_testing()
# The preview's pictures and values follow the theme; it writes candidates-preview.png into the build folder.
add_test(NAME kakiume_preview
  COMMAND sh "${KAKIUME_ROOT}/tests/preview.sh" "$<TARGET_FILE:kakiume_preview>" "${CMAKE_CURRENT_BINARY_DIR}")
add_executable(fcitx5_key_mapping_test "${KAKIUME_ROOT}/tests/fcitx5_key_mapping.cpp")
target_include_directories(fcitx5_key_mapping_test PRIVATE "${KAKIUME_ROOT}/include" "${CMAKE_CURRENT_SOURCE_DIR}")
target_link_libraries(fcitx5_key_mapping_test PRIVATE Fcitx5::Core Fcitx5::Utils)
add_test(NAME fcitx5_key_mapping COMMAND fcitx5_key_mapping_test)

# The window's painting; it writes what the window looks like into the build folder.
add_executable(fcitx5_candidate_paint_test "${KAKIUME_ROOT}/tests/fcitx5_candidate_paint.cpp")
target_include_directories(fcitx5_candidate_paint_test PRIVATE "${KAKIUME_ROOT}/include" "${CMAKE_CURRENT_SOURCE_DIR}")
target_link_libraries(fcitx5_candidate_paint_test PRIVATE PkgConfig::CANDIDATE_WINDOW)
add_test(NAME fcitx5_candidate_paint COMMAND fcitx5_candidate_paint_test "${CMAKE_CURRENT_BINARY_DIR}")

add_executable(fcitx5_headless_test "${KAKIUME_ROOT}/tests/fcitx5_headless.cpp")
target_include_directories(fcitx5_headless_test PRIVATE "${KAKIUME_ROOT}/include" /usr/include/Fcitx5/Module)
target_link_libraries(fcitx5_headless_test PRIVATE Fcitx5::Core Fcitx5::Utils)
add_dependencies(fcitx5_headless_test kakiume)
add_test(NAME fcitx5_headless COMMAND fcitx5_headless_test)
set_tests_properties(fcitx5_headless PROPERTIES TIMEOUT 60 ENVIRONMENT
  "KAKIUME_TEST_ROOT=${KAKIUME_ROOT};KAKIUME_TEST_ADDON_DIR=$<TARGET_FILE_DIR:kakiume>")

# The same test with Library=<absolute path> as written by the install step: this is how a
# user-local install works without FCITX_ADDON_DIRS or root.
add_test(NAME fcitx5_headless_abslib COMMAND fcitx5_headless_test)
set_tests_properties(fcitx5_headless_abslib PROPERTIES TIMEOUT 60 ENVIRONMENT
  "KAKIUME_TEST_ABSLIB=1;KAKIUME_TEST_ROOT=${KAKIUME_ROOT};KAKIUME_TEST_ADDON_DIR=$<TARGET_FILE_DIR:kakiume>")

# Install (default prefix is up to the caller; for the current user use ~/.local):
#   cmake --install build/fcitx5 --prefix ~/.local
# The addon conf is written at install time with the absolute library path, so fcitx5 finds
# the module outside its own libdir. libkakiume_core.so sits next to it (RPATH $ORIGIN).
install(TARGETS kakiume LIBRARY DESTINATION lib/fcitx5)
if(EXISTS "${KAKIUME_TOOL}")
  install(PROGRAMS "${KAKIUME_TOOL}" DESTINATION ${CMAKE_INSTALL_BINDIR})
else()
  message(WARNING "kakiume-tool not built (${KAKIUME_TOOL}); without it there is no setup, settings or word registration")
endif()
# Icons (made by `npm run icons` in tool/): the tool's app icon by the app id kakiume-tool (what KDE/GNOME
# look up on Wayland through the .desktop file) and the line-art logos fcitx5 shows for the input method (adapters/fcitx5/icons, made by tool/scripts/make-ime-icons.mjs, which `npm run icons` runs too).
set(KAKIUME_ICONS "${KAKIUME_ROOT}/tool/src-tauri/icons")
foreach(pair "32x32.png:32x32" "64x64.png:64x64" "128x128.png:128x128" "128x128@2x.png:256x256" "icon.png:512x512")
  string(REPLACE ":" ";" pair "${pair}")
  list(GET pair 0 icon_file)
  list(GET pair 1 icon_size)
  install(FILES "${KAKIUME_ICONS}/${icon_file}" DESTINATION share/icons/hicolor/${icon_size}/apps RENAME kakiume-tool.png)
endforeach()
install(FILES "${KAKIUME_ICONS}/app-icon.svg" DESTINATION share/icons/hicolor/scalable/apps RENAME kakiume-tool.svg)
# Input method icon and one per mode (hiragana / direct), shown in the tray and the status area.
# Underscores, not dashes: KDE's icon lookup shortens "fcitx-kakiume" to Breeze's "fcitx" (the penguin)
# before it looks in hicolor, which is why the Mozc icons are named fcitx_mozc_*.
install(FILES icons/fcitx_kakiume.svg icons/fcitx_kakiume_hiragana.svg icons/fcitx_kakiume_direct.svg
        DESTINATION share/icons/hicolor/scalable/apps)
# The .desktop file needs the absolute path of the tool (fcitx5 and the desktop may not see ~/.local/bin).
install(CODE "
  file(READ \"${CMAKE_CURRENT_SOURCE_DIR}/kakiume-tool.desktop.in\" desktop)
  string(REPLACE \"@TOOL@\" \"\${CMAKE_INSTALL_PREFIX}/bin/kakiume-tool\" desktop \"\${desktop}\")
  file(MAKE_DIRECTORY \"\$ENV{DESTDIR}\${CMAKE_INSTALL_PREFIX}/share/applications\")
  file(WRITE \"\$ENV{DESTDIR}\${CMAKE_INSTALL_PREFIX}/share/applications/kakiume-tool.desktop\" \"\${desktop}\")
")
install(FILES "${KAKIUME_CORE}" DESTINATION lib/fcitx5)
install(TARGETS kakiume_preview RUNTIME DESTINATION ${CMAKE_INSTALL_BINDIR})
# The dictionary builder (`cargo build --release` of the core makes it next to the library).
if(EXISTS "${KAKIUME_CORE_DIR}/kakiume-dict")
  install(PROGRAMS "${KAKIUME_CORE_DIR}/kakiume-dict" DESTINATION ${CMAKE_INSTALL_BINDIR})
endif()
install(FILES kakiume-im.conf DESTINATION share/fcitx5/inputmethod RENAME kakiume.conf)
install(CODE "
  file(MAKE_DIRECTORY \"\$ENV{DESTDIR}\${CMAKE_INSTALL_PREFIX}/share/fcitx5/addon\")
  file(WRITE \"\$ENV{DESTDIR}\${CMAKE_INSTALL_PREFIX}/share/fcitx5/addon/kakiume.conf\"
    \"[Addon]\\nName=Kakiume\\nCategory=InputMethod\\nLibrary=\${CMAKE_INSTALL_PREFIX}/lib/fcitx5/kakiume\\nType=SharedLibrary\\nOnDemand=True\\nConfigurable=False\\n\"
    \"[Addon/OptionalDependencies]\\n0=dbus\\n1=wayland\\n\")
")
