# Builds Wolf Halo.component (Audio Unit v2) around the CLAP that `cargo xtask bundle` makes.
cmake_minimum_required(VERSION 3.21)
set(CMAKE_OSX_DEPLOYMENT_TARGET 11.0 CACHE STRING "")
set(CMAKE_OSX_ARCHITECTURES "arm64" CACHE STRING "")
project(wolf-halo-au LANGUAGES C CXX OBJC OBJCXX)
set(CMAKE_CXX_STANDARD 17)

set(CLAP_WRAPPER_DOWNLOAD_DEPENDENCIES TRUE CACHE BOOL "")
set(CLAP_WRAPPER_BUILD_AUV2 TRUE CACHE BOOL "")
set(CLAP_WRAPPER_DONT_ADD_TARGETS TRUE CACHE BOOL "")

include(FetchContent)
FetchContent_Declare(clap-wrapper
    GIT_REPOSITORY https://github.com/free-audio/clap-wrapper.git
    GIT_TAG v0.9.1)
FetchContent_MakeAvailable(clap-wrapper)
# Newer Xcode flags old code in the wrapper's bundled fmt library; keep those as warnings.
target_compile_options(clap-wrapper-compile-options INTERFACE -Wno-error)

set(WOLF_HALO_CLAP "${CMAKE_CURRENT_SOURCE_DIR}/../target/bundled/Wolf Halo.clap")
if (NOT EXISTS "${WOLF_HALO_CLAP}")
    message(FATAL_ERROR "Run `cargo xtask bundle halo-plugin --release` first: ${WOLF_HALO_CLAP} is missing.")
endif()

add_library(wolf-halo-au MODULE)
target_add_auv2_wrapper(
    TARGET wolf-halo-au
    OUTPUT_NAME "Wolf Halo"
    BUNDLE_IDENTIFIER "com.benwolf21.wolf-halo.component"
    BUNDLE_VERSION "1.0.0"
    MANUFACTURER_NAME "Benjamin Abrahami"
    MANUFACTURER_CODE "Bnwf"
    SUBTYPE_CODE "WHlo"
    INSTRUMENT_TYPE "aufx"
    MACOS_EMBEDDED_CLAP_LOCATION "${WOLF_HALO_CLAP}")
