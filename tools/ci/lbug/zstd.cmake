# zstd_internal.h temporarily remaps ZSTD_isError for inlining. Its source
# undefines that macro before the external definition, losing our namespace.
# Keep the original headers and license, change only that definition in a
# build-directory copy. Never write into Cargo's shared registry.
if(NOT CMAKE_PROJECT_NAME STREQUAL "Lbug")
    return()
endif()
if(CMAKE_VERSION VERSION_LESS "3.19")
    message(FATAL_ERROR "Isolating the bundled Zstd requires CMake 3.19+")
endif()
# Let the private implementation keep its own inline macro. Parent users
# still call the prefixed external function.
remove_definitions(-DZSTD_isError=triai_lbug_ZSTD_isError)
function(triai_zstd_common)
    get_target_property(sources zstd SOURCES)
    list(FIND sources "common/zstd_common.cpp" index)
    if(index LESS 0)
        message(FATAL_ERROR "Unknown bundled Zstd source layout")
    endif()
    file(READ "${CMAKE_CURRENT_SOURCE_DIR}/common/zstd_common.cpp" original)
    string(REPLACE "unsigned ZSTD_isError(size_t code)" [[extern "C" unsigned triai_lbug_ZSTD_isError(size_t code)]]
           patched "${original}")
    if(patched STREQUAL original)
        message(FATAL_ERROR "Unexpected bundled Zstd error API")
    endif()
    set(copy "${CMAKE_CURRENT_BINARY_DIR}/triai_zstd_common.cpp")
    file(CONFIGURE OUTPUT "${copy}" CONTENT "${patched}" @ONLY)
    list(REMOVE_AT sources ${index})
    list(APPEND sources "${copy}")
    set_property(TARGET zstd PROPERTY SOURCES "${sources}")
endfunction()
cmake_language(DEFER CALL triai_zstd_common)
