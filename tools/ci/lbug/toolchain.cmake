# Run after project(Lbug) so nested compression sources and all their callers
# inherit the same private names. Leave unrelated Cargo CMake projects alone.
set(CMAKE_PROJECT_Lbug_INCLUDE "${CMAKE_CURRENT_LIST_DIR}/isolate.cmake")
set(CMAKE_PROJECT_zstd_INCLUDE "${CMAKE_CURRENT_LIST_DIR}/zstd.cmake")
