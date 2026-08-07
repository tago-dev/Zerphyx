cmake_minimum_required(VERSION 3.28)

project(Zerphyx
    VERSION 2.0.0
    DESCRIPTION "Competitive Environment Optimizer for Windows"
    LANGUAGES CXX
)

list(APPEND CMAKE_MODULE_PATH "${CMAKE_CURRENT_SOURCE_DIR}/cmake")

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

if(NOT CMAKE_RUNTIME_OUTPUT_DIRECTORY)
    set(CMAKE_RUNTIME_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/bin")
endif()

include(ZerphyxWarnings)

option(ZERPHYX_BUILD_TESTS "Build the test suite" ON)

#-------------------------------------------------------------------------------
# Targets
#-------------------------------------------------------------------------------
# zerphyx-core is deliberately the ONLY target added unconditionally.
#
# Phase 1 of MIGRATION.md builds the core against fakes, with no Win32 and
# no Qt. The platform, ipc, svc, ui and cli targets arrive in later phases;
# adding them here before they exist would let core silently acquire a
# dependency on them.
add_subdirectory(src/core)

if(ZERPHYX_BUILD_TESTS)
    enable_testing()
    add_subdirectory(tests)
endif()

#-------------------------------------------------------------------------------
# Architecture guard
#-------------------------------------------------------------------------------
# The dependency rule from ARCHITECTURE.md is enforced by the build graph,
# not by convention. zerphyx-core links nothing, so a platform dependency
# cannot be introduced without an explicit (and reviewable) change here.
get_target_property(_core_links zerphyx-core LINK_LIBRARIES)
if(_core_links)
    message(FATAL_ERROR
        "zerphyx-core must not link any library (found: ${_core_links}). "
        "See ARCHITECTURE.md - the domain depends on nothing."
    )
endif()
