# Unit tier -- core domain and application against fakes.
#
# Needs no administrator rights, no Windows-specific state, and no real
# system. It runs on any OS in CI, which is also how we prove zerphyx-core
# is genuinely platform-free.

include(FetchContent)

FetchContent_Declare(
    Catch2
    GIT_REPOSITORY https://github.com/catchorg/Catch2.git
    GIT_TAG v3.7.1
    GIT_SHALLOW TRUE
    EXCLUDE_FROM_ALL
)
FetchContent_MakeAvailable(Catch2)

# Treat Catch2's headers as system headers.
#
# Our warning set is strict enough (-Wold-style-cast, -Wconversion,
# -Wpedantic, all as errors) that a third-party header can fail the build for
# reasons that have nothing to do with our code. Marking it SYSTEM keeps the
# strictness pointed at Zerphyx and off our dependencies.
set_target_properties(Catch2 Catch2WithMain PROPERTIES SYSTEM TRUE)

add_executable(zerphyx-unit-tests
    unit/test_policy_engine.cpp
    unit/test_safety_validator.cpp
    unit/test_transaction.cpp
    unit/test_recovery_manager.cpp
    unit/test_use_cases.cpp
)

target_include_directories(zerphyx-unit-tests PRIVATE
    ${CMAKE_CURRENT_SOURCE_DIR}
)

target_link_libraries(zerphyx-unit-tests PRIVATE
    zerphyx-core
    Catch2::Catch2WithMain
)

zerphyx_set_warnings(zerphyx-unit-tests)

list(APPEND CMAKE_MODULE_PATH ${catch2_SOURCE_DIR}/extras)
include(Catch)
catch_discover_tests(zerphyx-unit-tests)
