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

    #---------------------------------------------------------------------------
    # Crash tier -- the phase 2 exit gate
    #---------------------------------------------------------------------------
    # Two binaries by necessity. The gate kills a process with TerminateProcess
    # at every mutation boundary, and that is only a faithful crash if the
    # victim is a separate process: no destructors, no unwinding, no flush. The
    # driver could not do it to itself without ending the test run.
    #
    # Like the platform tier this needs Windows, but no administrator rights --
    # it writes to HKCU and a scratch directory only.
    add_executable(zerphyx-crash-harness
        crash/crash_harness.cpp
    )

    target_include_directories(zerphyx-crash-harness PRIVATE
        ${CMAKE_CURRENT_SOURCE_DIR}/crash
    )

    target_link_libraries(zerphyx-crash-harness PRIVATE
        zerphyx-platform
    )

    zerphyx_set_warnings(zerphyx-crash-harness)

    add_executable(zerphyx-crash-tests
        crash/test_crash_recovery.cpp
    )

    target_include_directories(zerphyx-crash-tests PRIVATE
        ${CMAKE_CURRENT_SOURCE_DIR}/crash
    )

    target_link_libraries(zerphyx-crash-tests PRIVATE
        zerphyx-platform
        Catch2::Catch2WithMain
    )

    zerphyx_set_warnings(zerphyx-crash-tests)

    # The driver spawns the harness from its own output directory, so the
    # harness has to exist before the test runs.
    add_dependencies(zerphyx-crash-tests zerphyx-crash-harness)

    catch_discover_tests(zerphyx-crash-tests
        PROPERTIES LABELS "crash"
    )
endif()
