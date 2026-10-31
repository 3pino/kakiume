# fcitx5 adapter for kakiume. Build the Rust core first:
#   cargo build --release --manifest-path core/Cargo.toml
# then: cmake -S adapters/fcitx5 -B build/fcitx5 && cmake --build build/fcitx5
cmake_minimum_required(VERSION 3.16)
project(kakiume_fcitx5 CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)
if(NOT CMAKE_BUILD_TYPE)
  set(CMAKE_BUILD_TYPE Release)
endif()

find_package(Fcitx5Core REQUIRED)
find_package(Fcitx5Utils REQUIRED)

get_filename_component(KAKIUME_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../.." ABSOLUTE)
set(KAKIUME_CORE_DIR "${KAKIUME_ROOT}/core/target/release" CACHE PATH "Directory containing libkakiume_core.so")
find_library(KAKIUME_CORE kakiume_core PATHS "${KAKIUME_CORE_DIR}" NO_DEFAULT_PATH REQUIRED)

# Module name is "kakiume" -> kakiume.so, matching Library=kakiume in kakiume.conf.
add_library(kakiume MODULE kakiume_engine.cpp)
set_target_properties(kakiume PROPERTIES PREFIX "" BUILD_RPATH "${KAKIUME_CORE_DIR}" INSTALL_RPATH "\$ORIGIN")
target_include_directories(kakiume PRIVATE "${KAKIUME_ROOT}/include")
target_link_libraries(kakiume PRIVATE Fcitx5::Core Fcitx5::Utils "${KAKIUME_CORE}")

# Headless tests (in-process fcitx5 instance); they do not touch the running fcitx5.
enable_testing()
add_executable(fcitx5_key_mapping_test "${KAKIUME_ROOT}/tests/fcitx5_key_mapping.cpp")
target_include_directories(fcitx5_key_mapping_test PRIVATE "${KAKIUME_ROOT}/include" "${CMAKE_CURRENT_SOURCE_DIR}")
target_link_libraries(fcitx5_key_mapping_test PRIVATE Fcitx5::Core Fcitx5::Utils)
add_test(NAME fcitx5_key_mapping COMMAND fcitx5_key_mapping_test)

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
include(GNUInstallDirs)
install(TARGETS kakiume LIBRARY DESTINATION lib/fcitx5)
install(FILES "${KAKIUME_CORE}" DESTINATION lib/fcitx5)
install(FILES kakiume-im.conf DESTINATION share/fcitx5/inputmethod RENAME kakiume.conf)
install(CODE "
  file(MAKE_DIRECTORY \"\$ENV{DESTDIR}\${CMAKE_INSTALL_PREFIX}/share/fcitx5/addon\")
  file(WRITE \"\$ENV{DESTDIR}\${CMAKE_INSTALL_PREFIX}/share/fcitx5/addon/kakiume.conf\"
    \"[Addon]\\nName=Kakiume\\nCategory=InputMethod\\nLibrary=\${CMAKE_INSTALL_PREFIX}/lib/fcitx5/kakiume\\nType=SharedLibrary\\nOnDemand=True\\nConfigurable=False\\n\")
")
