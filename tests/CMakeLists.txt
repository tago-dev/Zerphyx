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
    unit/test_journal_codec.cpp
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
catch_discover_tests(zerphyx-unit-tests
    PROPERTIES LABELS "unit"
)

#-------------------------------------------------------------------------------
# Platform tier
#-------------------------------------------------------------------------------
# Exercises real Win32 APIs and a real disk. Windows only, and labelled so it
# can be excluded: `ctest -L unit` runs the portable tier alone.
#
# These tests write only to a scratch directory under the OS temp dir. They
# must never touch %ProgramData%\Zerphyx -- a test run that deleted a live
# session's journal would destroy the ability to roll that session back.
if(WIN32)
    add_executable(zerphyx-platform-tests
        platform/test_adapters.cpp
        platform/test_file_journal.cpp
        platform/test_service_adapter.cpp
    )

    target_link_libraries(zerphyx-platform-tests PRIVATE
        zerphyx-platform
        Catch2::Catch2WithMain
    )

    zerphyx_set_warnings(zerphyx-platform-tests)

    catch_discover_tests(zerphyx-platform-tests
        PROPERTIES LABELS "platform"
    )
endif()
