cmake_minimum_required(VERSION 3.28)

project(
    ztermy
    VERSION 0.5.4
    DESCRIPTION "A native Windows SSH terminal"
    LANGUAGES C CXX RC
)

# Some localized MSVC installations emit /showIncludes text as UTF-8 while
# CMake's compiler probe decodes the prefix using the active Windows code page.
# The resulting mojibake prevents Ninja from recording header dependencies.
# Correct only the known corrupted Simplified Chinese prefix so other locales
# keep the value detected by CMake.
if(MSVC
   AND CMAKE_GENERATOR MATCHES "^Ninja"
   AND CMAKE_CL_SHOWINCLUDES_PREFIX MATCHES "^娉")
    set(CMAKE_CL_SHOWINCLUDES_PREFIX "注意: 包含文件:  ")
    set(CMAKE_C_CL_SHOWINCLUDES_PREFIX "${CMAKE_CL_SHOWINCLUDES_PREFIX}")
    set(CMAKE_CXX_CL_SHOWINCLUDES_PREFIX "${CMAKE_CL_SHOWINCLUDES_PREFIX}")
endif()

include(CTest)
include(FetchContent)

option(ZTERMY_STATIC_BUILD "Build ztermy with the locally provided static Qt package" OFF)

if(ZTERMY_STATIC_BUILD)
    set(ZTERMY_PACKAGE_FLAVOR "static")
else()
    set(ZTERMY_PACKAGE_FLAVOR "dynamic")
endif()

set(OPENSSL_USE_STATIC_LIBS "${ZTERMY_STATIC_BUILD}")
set(OPENSSL_MSVC_STATIC_RT "${ZTERMY_STATIC_BUILD}")
if(ZTERMY_STATIC_BUILD)
    # Qt's package discovery may have cached the OpenSSL DLL import libraries
    # before this project requests a fully static release. Force FindOpenSSL to
    # resolve the matching MT static archive instead.
    unset(LIB_EAY_DEBUG CACHE)
    unset(LIB_EAY_RELEASE CACHE)
    unset(SSL_EAY_DEBUG CACHE)
    unset(SSL_EAY_RELEASE CACHE)
endif()
find_package(OpenSSL 3.0 REQUIRED COMPONENTS Crypto)

set(
    GHOSTTY_ZIG_BUILD_FLAGS
    # The source archive has no Git metadata. Never infer Ghostty's version
    # from the enclosing ztermy checkout/tag; match the pinned build.zig.zon.
    "-Dsimd=false;-Dversion-string=1.3.2-dev"
    CACHE STRING
    "Additional flags passed to the libghostty-vt Zig build"
    FORCE
)

if(CMAKE_BUILD_TYPE STREQUAL "Debug")
    list(APPEND GHOSTTY_ZIG_BUILD_FLAGS "-Doptimize=ReleaseFast")
endif()

FetchContent_Declare(
    ghostty
    URL https://github.com/ghostty-org/ghostty/archive/ae8727401d8c549671c36cdc326a94f47c94b635.tar.gz
    URL_HASH SHA256=da5a400b145aa9d1a4c7e44219d3b74d49fb7f0973666f0eb3933894f308fb02
    PATCH_COMMAND "${CMAKE_COMMAND}" "-DGHOSTTY_SOURCE_DIR=<SOURCE_DIR>"
        -P "${CMAKE_CURRENT_SOURCE_DIR}/cmake/ApplyGhosttyImageLimits.cmake"
    DOWNLOAD_EXTRACT_TIMESTAMP TRUE
)
if(FETCHCONTENT_SOURCE_DIR_GHOSTTY)
    # Local source overrides bypass FetchContent's PATCH_COMMAND entirely.
    set(GHOSTTY_SOURCE_DIR "${FETCHCONTENT_SOURCE_DIR_GHOSTTY}")
    include(cmake/ApplyGhosttyImageLimits.cmake)
    unset(GHOSTTY_SOURCE_DIR)
endif()
FetchContent_MakeAvailable(ghostty)

FetchContent_Declare(
    libssh2
    URL https://github.com/libssh2/libssh2/releases/download/libssh2-1.11.1/libssh2-1.11.1.tar.gz
    URL_HASH SHA256=d9ec76cbe34db98eec3539fe2c899d26b0c837cb3eb466a56b0f109cabf658f7
    DOWNLOAD_EXTRACT_TIMESTAMP TRUE
    SYSTEM
    EXCLUDE_FROM_ALL
)

function(ztermy_add_libssh2)
    set(CMAKE_POLICY_VERSION_MINIMUM 3.10)
    set(CMAKE_POLICY_DEFAULT_CMP0077 NEW)
    set(CMAKE_POLICY_DEFAULT_CMP0126 NEW)
    set(CMAKE_EXPORT_NO_PACKAGE_REGISTRY ON)
    set(BUILD_TESTING OFF)
    set(BUILD_EXAMPLES OFF)
    set(BUILD_STATIC_LIBS ON)
    set(BUILD_SHARED_LIBS OFF)
    set(CRYPTO_BACKEND OpenSSL)
    set(ENABLE_DEBUG_LOGGING OFF)
    FetchContent_MakeAvailable(libssh2)
endfunction()

ztermy_add_libssh2()

find_package(Qt6 6.8 REQUIRED COMPONENTS Core Gui LinguistTools Network Quick QuickControls2 Svg)

get_target_property(ZTERMY_QT_CORE_TARGET_TYPE Qt6::Core TYPE)
if(ZTERMY_STATIC_BUILD AND NOT ZTERMY_QT_CORE_TARGET_TYPE STREQUAL "STATIC_LIBRARY")
    message(FATAL_ERROR
        "ZTERMY_STATIC_BUILD requires a static Qt package, but Qt6::Core is "
        "${ZTERMY_QT_CORE_TARGET_TYPE}. Set ZTERMY_QT_STATIC_ROOT before configuring."
    )
elseif(NOT ZTERMY_STATIC_BUILD AND NOT ZTERMY_QT_CORE_TARGET_TYPE STREQUAL "SHARED_LIBRARY")
    message(FATAL_ERROR
        "The dynamic developer presets require a shared Qt package, but Qt6::Core is "
        "${ZTERMY_QT_CORE_TARGET_TYPE}. Set ZTERMY_QT_DYNAMIC_ROOT before configuring."
    )
endif()

qt_standard_project_setup(REQUIRES 6.8)

set(ZTERMY_GENERATED_DIRECTORY "${CMAKE_CURRENT_BINARY_DIR}/generated")
file(MAKE_DIRECTORY "${ZTERMY_GENERATED_DIRECTORY}")
include(cmake/BuildIdentity.cmake)
configure_file(
    cmake/ztermy_version.h.in
    "${ZTERMY_GENERATED_DIRECTORY}/ztermy_version.h"
    @ONLY
)

qt_add_executable(ztermy_windows_icon_generator
    tools/WindowsIconGenerator.cpp
)
target_compile_features(ztermy_windows_icon_generator PRIVATE cxx_std_23)
target_link_libraries(ztermy_windows_icon_generator PRIVATE Qt6::Core Qt6::Gui Qt6::Svg)
set_target_properties(ztermy_windows_icon_generator PROPERTIES
    AUTOMOC OFF
    AUTOUIC OFF
    WIN32_EXECUTABLE FALSE
)

set(ZTERMY_BRANDING_SOURCE_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}/resources/branding")
set(ZTERMY_APP_ICON_SOURCE "${ZTERMY_BRANDING_SOURCE_DIRECTORY}/ztermy-app-icon.svg")
set(ZTERMY_APP_ICON_SMALL_SOURCE "${ZTERMY_BRANDING_SOURCE_DIRECTORY}/ztermy-app-icon-small.svg")
set(ZTERMY_GENERATED_BRANDING_DIRECTORY "${ZTERMY_GENERATED_DIRECTORY}/branding")
set(ZTERMY_WINDOWS_ICON_PATH "${ZTERMY_GENERATED_DIRECTORY}/ztermy.ico")
set(ZTERMY_BRANDING_PNG_PATHS)
foreach(icon_size 16 20 24 32 40 48 64 128 256)
    list(APPEND ZTERMY_BRANDING_PNG_PATHS
        "${ZTERMY_GENERATED_BRANDING_DIRECTORY}/ztermy-${icon_size}.png"
    )
endforeach()
add_custom_command(
    OUTPUT
        "${ZTERMY_WINDOWS_ICON_PATH}"
        ${ZTERMY_BRANDING_PNG_PATHS}
    COMMAND "$<TARGET_FILE:ztermy_windows_icon_generator>"
            "${ZTERMY_APP_ICON_SOURCE}"
            "${ZTERMY_APP_ICON_SMALL_SOURCE}"
            "${ZTERMY_WINDOWS_ICON_PATH}"
            "${ZTERMY_GENERATED_BRANDING_DIRECTORY}"
    DEPENDS
        ztermy_windows_icon_generator
        "${ZTERMY_APP_ICON_SOURCE}"
        "${ZTERMY_APP_ICON_SMALL_SOURCE}"
    COMMENT "Generating ztermy PNG and Windows ICO branding assets from SVG masters"
    VERBATIM
)
add_custom_target(ztermy_branding_assets
    DEPENDS
        "${ZTERMY_WINDOWS_ICON_PATH}"
        ${ZTERMY_BRANDING_PNG_PATHS}
)

configure_file(
    resources/windows/ztermy.rc.in
    "${ZTERMY_GENERATED_DIRECTORY}/ztermy.rc"
    @ONLY
)
set_property(
    SOURCE "${ZTERMY_GENERATED_DIRECTORY}/ztermy.rc"
    APPEND PROPERTY OBJECT_DEPENDS "${ZTERMY_WINDOWS_ICON_PATH}"
)

add_library(ztermy_core_config STATIC
    src/core/config/ApplicationLaunchArguments.cpp
    src/core/config/ApplicationLaunchArguments.cpp
    src/core/config/ApplicationLaunchRequest.cpp
    src/core/config/ApplicationLaunchRequest.h
    src/core/config/ApplicationPaths.cpp
    src/core/config/ApplicationPaths.h
    src/core/config/ApplicationSettings.cpp
    src/core/config/ApplicationSettings.h
    src/core/config/ApplicationSettingsTokens.cpp
    src/core/config/TerminalColorScheme.h
    src/core/config/TerminalThemeCatalog.cpp
    src/core/config/TerminalThemeCatalog.h
)

add_library(ztermy_core_persistence STATIC
    src/core/persistence/LastKnownGoodFile.cpp
    src/core/persistence/LastKnownGoodFile.h
)

add_library(ztermy_core_windowing STATIC
    src/core/windowing/WindowPresenter.cpp
    src/core/windowing/WindowPresenter.h
    src/core/windowing/WindowStateTransitions.cpp
    src/core/windowing/WindowStateTransitions.h
)

add_library(ztermy_application_actions STATIC
    src/application/actions/ActionRegistry.cpp
    src/application/actions/ActionRegistry.h
)

target_compile_features(ztermy_application_actions PUBLIC cxx_std_23)
target_include_directories(ztermy_application_actions PUBLIC src)
target_link_libraries(ztermy_application_actions PUBLIC Qt6::Core Qt6::Gui)

add_library(ztermy_core_diagnostics STATIC
    src/core/diagnostics/LatencyHistogram.cpp
    src/core/diagnostics/LatencyHistogram.h
)

add_library(ztermy_application_diagnostics STATIC
    src/application/diagnostics/DiagnosticReporter.cpp
    src/application/diagnostics/DiagnosticReporter.h
    src/application/diagnostics/PerformanceEvidence.cpp
    src/application/diagnostics/PerformanceEvidence.h
)
target_compile_features(ztermy_application_diagnostics PUBLIC cxx_std_23)
target_include_directories(ztermy_application_diagnostics PUBLIC src)
target_link_libraries(ztermy_application_diagnostics
    PUBLIC
        ztermy_core_config
        Qt6::Core
        Qt6::Gui
)

add_library(ztermy_credential_vault STATIC
    src/application/ai/AiSecretStore.cpp
    src/application/ai/AiSecretStore.h
    src/application/security/CredentialVaultCoordinator.cpp
    src/application/security/CredentialVaultCoordinator.h
    src/core/security/CredentialVault.cpp
    src/core/security/CredentialVault.h
    src/core/security/SensitiveByteArray.h
    src/infrastructure/security/InMemoryCredentialVault.cpp
    src/infrastructure/security/InMemoryCredentialVault.h
    src/infrastructure/security/PortableCredentialVault.cpp
    src/infrastructure/security/PortableCredentialVault.h
    src/platform/windows/WindowsCredentialVault.cpp
    src/platform/windows/WindowsCredentialVault.h
)

target_compile_features(ztermy_credential_vault PUBLIC cxx_std_23)
target_include_directories(ztermy_credential_vault PUBLIC src)
target_compile_definitions(ztermy_credential_vault PRIVATE
    NOMINMAX
    UNICODE
    WIN32_LEAN_AND_MEAN
    _UNICODE
)
target_link_libraries(ztermy_credential_vault
    PUBLIC Qt6::Core
    PRIVATE OpenSSL::Crypto Advapi32
)

target_compile_features(ztermy_core_diagnostics PUBLIC cxx_std_23)
target_include_directories(ztermy_core_diagnostics PUBLIC src)

target_compile_features(ztermy_core_config PUBLIC cxx_std_23)
target_include_directories(ztermy_core_config PUBLIC src)
target_link_libraries(ztermy_core_config PUBLIC ztermy_core_persistence Qt6::Core)

target_compile_features(ztermy_core_persistence PUBLIC cxx_std_23)
target_include_directories(ztermy_core_persistence PUBLIC src)
target_link_libraries(ztermy_core_persistence PUBLIC Qt6::Core)

target_compile_features(ztermy_core_windowing PUBLIC cxx_std_23)
target_include_directories(ztermy_core_windowing PUBLIC src)
target_link_libraries(ztermy_core_windowing PUBLIC Qt6::Core Qt6::Gui)

add_library(ztermy_terminal_transport STATIC
    src/infrastructure/terminal/ConPtyProcess.cpp
    src/infrastructure/terminal/ConPtyProcess.h
    src/infrastructure/terminal/ConPtyRuntime.cpp
    src/infrastructure/terminal/ConPtyRuntime.h
)

target_compile_features(ztermy_terminal_transport PUBLIC cxx_std_23)
target_include_directories(ztermy_terminal_transport PUBLIC src "${ZTERMY_GENERATED_DIRECTORY}")
target_compile_definitions(ztermy_terminal_transport PRIVATE
    NOMINMAX
    UNICODE
    WIN32_LEAN_AND_MEAN
    _UNICODE
)
target_link_libraries(ztermy_terminal_transport PRIVATE Advapi32 Userenv Qt6::Core)
include(cmake/ConPtyRuntime.cmake)

add_library(ztermy_ssh_transport STATIC
    src/infrastructure/ssh/ExplicitProxyTunnel.cpp
    src/infrastructure/ssh/ExplicitProxyTunnel.h
    src/infrastructure/ssh/Libssh2Runtime.cpp
    src/infrastructure/ssh/Libssh2Runtime.h
    src/infrastructure/ssh/Libssh2Session.cpp
    src/infrastructure/ssh/Libssh2ErrorMapping.cpp
    src/infrastructure/ssh/Libssh2ErrorMapping.h
    src/infrastructure/ssh/Libssh2Session.h
    src/infrastructure/ssh/SshByteTransport.h
    src/infrastructure/ssh/SshDirectTcpipTransport.cpp
    src/infrastructure/ssh/SshDirectTcpipTransport.h
    src/infrastructure/ssh/WindowsTcpSocket.cpp
    src/infrastructure/ssh/WindowsTcpSocket.h
    src/infrastructure/ssh/WindowsTcpListener.cpp
    src/infrastructure/ssh/WindowsTcpListener.h
)

add_library(ztermy_ssh_domain STATIC
    src/domain/ssh/SshConnectionState.cpp
    src/domain/ssh/SshConnectionState.h
    src/domain/ssh/SshHostKey.cpp
    src/domain/ssh/SshHostKey.h
    src/domain/ssh/SshIdentityResolver.cpp
    src/domain/ssh/SshIdentityResolver.h
    src/domain/ssh/SshKeychain.cpp
    src/domain/ssh/SshKeychain.h
    src/domain/ssh/SshProfile.cpp
    src/domain/ssh/SshProfile.h
    src/domain/ssh/SshTarget.cpp
    src/domain/ssh/SshTarget.h
)

add_library(ztermy_remote_telemetry STATIC
    src/domain/telemetry/RemoteTelemetry.cpp
    src/domain/telemetry/RemoteTelemetry.h
)

add_library(ztermy_sftp_domain STATIC
    src/domain/sftp/RemoteMovePlan.cpp
    src/domain/sftp/RemoteMovePlan.h
    src/domain/sftp/SftpTypes.cpp
    src/domain/sftp/SftpTypes.h
    src/domain/sftp/TransferBatch.cpp
    src/domain/sftp/TransferBatch.h
    src/domain/sftp/TransferPlanner.cpp
    src/domain/sftp/TransferPlanner.h
    src/domain/sftp/TransferQueue.cpp
    src/domain/sftp/TransferQueue.h
)

add_library(ztermy_forwarding_domain STATIC
    src/domain/forwarding/PortForwardingRule.cpp
    src/domain/forwarding/PortForwardingRule.h
    src/domain/forwarding/Socks5Protocol.cpp
    src/domain/forwarding/Socks5Protocol.h
)

add_library(ztermy_forwarding_persistence STATIC
    src/infrastructure/forwarding/PortForwardingRuleStore.cpp
    src/infrastructure/forwarding/PortForwardingRuleStore.h
)

add_library(ztermy_forwarding_session STATIC
    src/application/forwarding/PortForwardingJob.cpp
    src/application/forwarding/PortForwardingJob.h
)

add_library(ztermy_ssh_persistence STATIC
    src/infrastructure/ssh/KnownHostsStore.cpp
    src/infrastructure/ssh/KnownHostsStore.h
    src/infrastructure/ssh/OpenSshKnownHostsImporter.cpp
    src/infrastructure/ssh/OpenSshKnownHostsImporter.h
    src/infrastructure/ssh/OpenSshConfigImporter.cpp
    src/infrastructure/ssh/OpenSshConfigImporter.h
    src/infrastructure/ssh/SshKeychainStore.cpp
    src/infrastructure/ssh/SshKeychainStore.h
    src/infrastructure/ssh/SshProfileStore.cpp
    src/infrastructure/ssh/SshProfileStore.h
)

add_library(ztermy_workbench_domain STATIC
    src/domain/workbench/QuickCommand.cpp
    src/domain/workbench/QuickCommand.h
    src/domain/workbench/ScriptDefinition.cpp
    src/domain/workbench/ScriptDefinition.h
    src/domain/workbench/ScriptExecution.cpp
    src/domain/workbench/ScriptExecution.h
    src/domain/workbench/ShellHistory.cpp
    src/domain/workbench/ShellHistory.h
    src/domain/workbench/ScriptRecorder.cpp
    src/domain/workbench/ScriptRecorder.h
    src/domain/workbench/WorkspaceState.cpp
    src/domain/workbench/TerminalWorkspaceTransfer.cpp
    src/domain/workbench/WorkspaceState.h
)

add_library(ztermy_workbench_persistence STATIC
    src/infrastructure/workbench/PowerShellHistoryReader.cpp
    src/infrastructure/workbench/PowerShellHistoryReader.h
    src/infrastructure/workbench/QuickCommandStore.cpp
    src/infrastructure/workbench/QuickCommandStore.h
    src/infrastructure/workbench/ScriptStore.cpp
    src/infrastructure/workbench/ScriptStore.h
    src/infrastructure/workbench/WorkspaceStateStore.cpp
    src/infrastructure/workbench/WorkspaceStateStore.h
)

target_compile_features(ztermy_workbench_domain PUBLIC cxx_std_23)
target_include_directories(ztermy_workbench_domain PUBLIC src)

target_compile_features(ztermy_workbench_persistence PUBLIC cxx_std_23)
target_include_directories(ztermy_workbench_persistence PUBLIC src)
target_link_libraries(ztermy_workbench_persistence
    PUBLIC ztermy_workbench_domain
    PRIVATE ztermy_core_persistence Qt6::Core
)

target_compile_features(ztermy_ssh_domain PUBLIC cxx_std_23)
target_include_directories(ztermy_ssh_domain PUBLIC src)
target_compile_features(ztermy_remote_telemetry PUBLIC cxx_std_23)
target_include_directories(ztermy_remote_telemetry PUBLIC src)

target_compile_features(ztermy_sftp_domain PUBLIC cxx_std_23)
target_include_directories(ztermy_sftp_domain PUBLIC src)

target_compile_features(ztermy_forwarding_domain PUBLIC cxx_std_23)
target_include_directories(ztermy_forwarding_domain PUBLIC src)

target_compile_features(ztermy_forwarding_persistence PUBLIC cxx_std_23)
target_include_directories(ztermy_forwarding_persistence PUBLIC src)
target_link_libraries(ztermy_forwarding_persistence
    PUBLIC ztermy_forwarding_domain
    PRIVATE ztermy_core_persistence Qt6::Core
)

target_compile_features(ztermy_forwarding_session PUBLIC cxx_std_23)
target_include_directories(ztermy_forwarding_session PUBLIC src)
target_compile_definitions(ztermy_forwarding_session PRIVATE
    NOMINMAX
    UNICODE
    WIN32_LEAN_AND_MEAN
    _UNICODE
)
target_link_libraries(ztermy_forwarding_session
    PUBLIC
        ztermy_forwarding_domain
        ztermy_ssh_connection
    PRIVATE
        ztermy_ssh_transport
        Qt6::Core
)

target_compile_features(ztermy_ssh_persistence PUBLIC cxx_std_23)
target_include_directories(ztermy_ssh_persistence PUBLIC src)
target_link_libraries(ztermy_ssh_persistence
    PUBLIC ztermy_ssh_domain
    PRIVATE ztermy_core_persistence Qt6::Core
)

add_library(ztermy_known_hosts_application STATIC
    src/application/ssh/KnownHostsController.cpp
    src/application/ssh/KnownHostsController.h
)
target_compile_features(ztermy_known_hosts_application PUBLIC cxx_std_23)
target_include_directories(ztermy_known_hosts_application PUBLIC src)
target_link_libraries(ztermy_known_hosts_application
    PUBLIC
        ztermy_ssh_persistence
        Qt6::Core
    PRIVATE
        Qt6::Gui
)
if(MSVC)
    target_compile_options(ztermy_known_hosts_application PRIVATE
        /permissive-
        /utf-8
        /W4
        /Zc:__cplusplus
    )
endif()

add_library(ztermy_keychain_application STATIC
    src/application/ssh/KeychainController.cpp
    src/application/ssh/KeychainController.h
    src/application/ssh/SshKeychainMigration.cpp
    src/application/ssh/SshKeychainMigration.h
)
target_compile_features(ztermy_keychain_application PUBLIC cxx_std_23)
target_include_directories(ztermy_keychain_application PUBLIC src)
target_link_libraries(ztermy_keychain_application
    PUBLIC
        ztermy_ssh_persistence
        ztermy_credential_vault
        Qt6::Core
    PRIVATE
        Qt6::Gui
)
if(MSVC)
    target_compile_options(ztermy_keychain_application PRIVATE
        /permissive-
        /utf-8
        /W4
        /Zc:__cplusplus
    )
endif()

target_compile_features(ztermy_ssh_transport PUBLIC cxx_std_23)
target_include_directories(ztermy_ssh_transport PUBLIC src)
target_link_libraries(ztermy_ssh_transport
    PUBLIC
        ztermy_sftp_domain
        ztermy_ssh_domain
    PRIVATE
        libssh2::libssh2_static
        ws2_32
)

add_library(ztermy_terminal_engine STATIC
    src/domain/terminal/CommandBlockAssembler.cpp
    src/domain/terminal/CommandBlockAssembler.h
    src/domain/terminal/CommandBlockStore.cpp
    src/domain/terminal/CommandBlockStore.h
    src/domain/terminal/GhosttyTerminalEngine.cpp
    src/domain/terminal/SemanticPromptNormalizer.cpp
    src/domain/terminal/SemanticPromptNormalizer.h
    src/domain/terminal/GhosttyInputMapping.cpp
    src/domain/terminal/GhosttyImageSnapshot.cpp
    src/domain/terminal/GhosttyImageSnapshot.h
    src/domain/terminal/GhosttyImagePolicy.cpp
    src/domain/terminal/GhosttyHostAllocator.cpp
    src/domain/terminal/GhosttyHostAllocator.h
    src/domain/terminal/GhosttyImageBudget.cpp
    src/domain/terminal/GhosttyImageBudget.h
    src/domain/terminal/GhosttyImagePolicy.h
    src/domain/terminal/GhosttyImageExtension.h
    src/domain/terminal/GhosttySixelBridge.cpp
    src/domain/terminal/GhosttySixelBridge.h
    src/domain/terminal/SixelDecoder.cpp
    src/domain/terminal/SixelDecoder.h
    src/domain/terminal/TerminalGraphicsStream.cpp
    src/domain/terminal/TerminalGraphicsStream.h
    src/domain/terminal/TerminalImage.h
    src/domain/terminal/GhosttyTerminalEngine.h
    src/domain/terminal/TerminalLinkDetector.cpp
    src/domain/terminal/TerminalLinkDetector.h
    src/domain/terminal/ShellPathQuoter.cpp
    src/domain/terminal/ShellPathQuoter.h
    src/domain/terminal/TerminalEngine.h
    src/domain/terminal/TerminalOutputSink.h
    src/domain/terminal/ShellIntegrationDecoder.cpp
    src/domain/terminal/ShellIntegrationDecoder.h
    src/domain/terminal/SemanticTerminalObserver.cpp
    src/domain/terminal/SemanticTerminalObserver.h
)

add_library(ztermy_ai_domain STATIC
    src/domain/ai/AiAgentGuard.cpp
    src/domain/ai/AiAgentGuard.h
    src/domain/ai/AiQuickMessage.cpp
    src/domain/ai/AiQuickMessage.h
    src/domain/ai/AiUserSkill.cpp
    src/domain/ai/AiUserSkill.h
    src/domain/ai/AiPermissionPolicy.cpp
    src/domain/ai/AiPermissionPolicy.h
    src/domain/ai/AiProviderRetryPolicy.cpp
    src/domain/ai/AiProviderRetryPolicy.h
    src/domain/ai/AiProviderRecoveryPolicy.cpp
    src/domain/ai/AiProviderRecoveryPolicy.h
    src/domain/ai/AiProviderReplayCodec.cpp
    src/domain/ai/AiProviderReplayCodec.h
    src/domain/ai/AiProviderTypes.h
    src/domain/ai/AiToolEvidence.cpp
    src/domain/ai/AiToolEvidence.h
    src/domain/ai/AiToolDispatchLedger.cpp
    src/domain/ai/AiToolDispatchLedger.h
    src/domain/ai/AiUsageReporting.cpp
    src/domain/ai/AiUsageReporting.h
    src/domain/ai/McpToolRegistry.cpp
    src/domain/ai/McpToolRegistry.h
    src/domain/ai/NdjsonParser.cpp
    src/domain/ai/NdjsonParser.h
    src/domain/ai/ServerSentEventParser.cpp
    src/domain/ai/ServerSentEventParser.h
    src/domain/ai/AiContextCompactor.cpp
    src/domain/ai/AiContextCompactor.h
    src/domain/ai/AiCommandEcho.cpp
    src/domain/ai/AiCommandEcho.h
)

target_compile_features(ztermy_ai_domain PUBLIC cxx_std_23)
target_include_directories(ztermy_ai_domain PUBLIC src)
target_link_libraries(ztermy_ai_domain PRIVATE Qt6::Core)

add_library(ztermy_ai_permission_store STATIC
    src/infrastructure/ai/AiPermissionRuleStore.cpp
    src/infrastructure/ai/AiPermissionRuleStore.h
)

target_compile_features(ztermy_ai_permission_store PUBLIC cxx_std_23)
target_include_directories(ztermy_ai_permission_store PUBLIC src)
target_link_libraries(ztermy_ai_permission_store
    PUBLIC ztermy_ai_domain Qt6::Core
    PRIVATE ztermy_core_persistence
)

add_library(ztermy_ai_quick_message_store STATIC
    src/infrastructure/ai/AiQuickMessageStore.cpp
    src/infrastructure/ai/AiQuickMessageStore.h
)

target_compile_features(ztermy_ai_quick_message_store PUBLIC cxx_std_23)
target_include_directories(ztermy_ai_quick_message_store PUBLIC src)
target_link_libraries(ztermy_ai_quick_message_store
    PUBLIC ztermy_ai_domain Qt6::Core
)

add_library(ztermy_ai_user_skill_catalog STATIC
    src/infrastructure/ai/AiUserSkillCatalog.cpp
    src/infrastructure/ai/AiUserSkillCatalog.h
)

target_compile_features(ztermy_ai_user_skill_catalog PUBLIC cxx_std_23)
target_include_directories(ztermy_ai_user_skill_catalog PUBLIC src)
target_link_libraries(ztermy_ai_user_skill_catalog
    PUBLIC ztermy_ai_domain Qt6::Core
)

add_library(ztermy_ai_context STATIC
    src/domain/ai/AiCommandTracker.cpp
    src/domain/ai/AiCommandTracker.h
    src/domain/ai/AiReadTools.cpp
    src/domain/ai/AiReadTools.h
    src/domain/ai/AiTerminalCapabilityAdapter.cpp
    src/domain/ai/AiTerminalCapabilityAdapter.h
    src/domain/ai/AiTerminalFrameTracker.cpp
    src/domain/ai/AiTerminalFrameTracker.h
    src/domain/ai/AiContextBroker.cpp
    src/domain/ai/AiContextBroker.h
    src/domain/ai/AiContextRedactor.cpp
    src/domain/ai/AiContextRedactor.h
    src/domain/ai/AiContextSerializer.cpp
    src/domain/ai/AiContextSerializer.h
)

target_compile_features(ztermy_ai_context PUBLIC cxx_std_23)
target_include_directories(ztermy_ai_context PUBLIC src)
target_link_libraries(ztermy_ai_context
    PUBLIC ztermy_ai_domain ztermy_terminal_engine
    PRIVATE Qt6::Core
)

add_library(ztermy_ai_provider STATIC
    src/infrastructure/ai/AiTraceSanitizer.cpp
    src/infrastructure/ai/AiTraceSanitizer.h
    src/infrastructure/ai/ProviderEndpointResolver.cpp
    src/infrastructure/ai/ProviderEndpointResolver.h
    src/infrastructure/ai/ProviderErrorParser.cpp
    src/infrastructure/ai/ProviderErrorParser.h
    src/infrastructure/ai/ProviderHttpClient.cpp
    src/infrastructure/ai/ProviderHttpClient.h
    src/infrastructure/ai/ProviderModelCatalog.cpp
    src/infrastructure/ai/ProviderModelCatalog.h
    src/infrastructure/ai/ProviderRequestFactory.cpp
    src/infrastructure/ai/ProviderRequestFactory.h
    src/infrastructure/ai/ProviderStreamMapper.cpp
    src/infrastructure/ai/ProviderStreamMapper.h
    src/infrastructure/ai/OpenAiSubscriptionAuthProtocol.cpp
    src/infrastructure/ai/OpenAiSubscriptionAuthProtocol.h
    src/infrastructure/ai/OpenAiSubscriptionAuthSession.cpp
    src/infrastructure/ai/OpenAiSubscriptionAuthSession.h
    src/infrastructure/ai/OpenAiSubscriptionTokenRefresher.cpp
    src/infrastructure/ai/OpenAiSubscriptionTokenRefresher.h
    src/infrastructure/ai/OpenAiSubscriptionUsage.cpp
    src/infrastructure/ai/OpenAiSubscriptionUsage.h
)

target_compile_features(ztermy_ai_provider PUBLIC cxx_std_23)
target_include_directories(ztermy_ai_provider PUBLIC src)
target_link_libraries(ztermy_ai_provider
    PUBLIC ztermy_ai_domain Qt6::Network
    PRIVATE Qt6::Core
)

add_library(ztermy_ai_evaluation STATIC
    src/infrastructure/ai/AiEvaluationHarness.cpp
    src/infrastructure/ai/AiEvaluationHarness.h
)

target_compile_features(ztermy_ai_evaluation PUBLIC cxx_std_23)
target_include_directories(ztermy_ai_evaluation PUBLIC src)
target_link_libraries(ztermy_ai_evaluation PUBLIC Qt6::Core)

add_library(ztermy_mcp_protocol STATIC
    src/infrastructure/ai/McpJsonRpcProtocol.cpp
    src/infrastructure/ai/McpJsonRpcProtocol.h
    src/infrastructure/ai/McpServerStore.cpp
    src/infrastructure/ai/McpServerStore.h
    src/infrastructure/ai/McpStdioClient.cpp
    src/infrastructure/ai/McpStdioClient.h
)

target_compile_features(ztermy_mcp_protocol PUBLIC cxx_std_23)
target_include_directories(ztermy_mcp_protocol PUBLIC src)
target_link_libraries(ztermy_mcp_protocol
    PUBLIC ztermy_ai_domain Qt6::Core
    PRIVATE ztermy_core_persistence
)

add_library(ztermy_ai_conversation_store STATIC
    src/infrastructure/ai/AiConversationStore.cpp
    src/infrastructure/ai/AiConversationStore.h
)

target_compile_features(ztermy_ai_conversation_store PUBLIC cxx_std_23)
target_include_directories(ztermy_ai_conversation_store PUBLIC src)
target_link_libraries(ztermy_ai_conversation_store
    PUBLIC ztermy_ai_domain ztermy_credential_vault Qt6::Core
    PRIVATE ztermy_core_persistence OpenSSL::Crypto
)

add_library(ztermy_ai_application STATIC
    src/application/ai/AiActivityModel.cpp
    src/application/ai/AiActivityModel.h
    src/application/ai/AiActionToolDispatcher.cpp
    src/application/ai/AiActionToolDispatcher.h
    src/application/ai/AiConversationModel.cpp
    src/application/ai/AiConversationModel.h
    src/application/ai/AiConversationHistoryModel.cpp
    src/application/ai/AiConversationHistoryModel.h
    src/application/ai/AiNativeToolCatalog.cpp
    src/application/ai/AiNativeToolCatalog.h
    src/application/ai/AiPrivacyDiagnostics.cpp
    src/application/ai/AiPrivacyDiagnostics.h
    src/application/ai/McpRuntimeManager.cpp
    src/application/ai/McpRuntimeManager.h
    src/application/ai/AiReadToolDispatcher.cpp
    src/application/ai/AiReadToolDispatcher.h
    src/application/ai/AiSftpReadTool.cpp
    src/application/ai/AiSftpReadTool.h
    src/application/ai/AiSftpListTool.cpp
    src/application/ai/AiSftpListTool.h
    src/application/ai/AiTerminalOutputTool.cpp
    src/application/ai/AiTerminalOutputTool.h
    src/application/ai/AiSystemPromptBuilder.cpp
    src/application/ai/AiSystemPromptBuilder.h
    src/application/ai/AiTurnRunner.cpp
    src/application/ai/AiTurnRunner.h
    src/application/ai/AiUserSkillTool.cpp
    src/application/ai/AiUserSkillTool.h
    src/application/ai/AiTerminalFrameTool.cpp
    src/application/ai/AiTerminalFrameTool.h
    src/application/ai/AiWaitCommandTool.cpp
    src/application/ai/AiWaitCommandTool.h
)

target_compile_features(ztermy_ai_application PUBLIC cxx_std_23)
target_include_directories(ztermy_ai_application PUBLIC src)
target_link_libraries(ztermy_ai_application
    PUBLIC ztermy_ai_context ztermy_ai_domain ztermy_ai_provider ztermy_mcp_protocol Qt6::Core
    PRIVATE ztermy_ai_conversation_store ztermy_core_persistence ztermy_sftp_domain
)

add_library(ztermy_session_logging STATIC
    src/application/logging/ConnectionHistoryController.cpp
    src/application/logging/ConnectionHistoryController.h
    src/domain/logging/ConnectionHistory.cpp
    src/domain/logging/ConnectionHistory.h
    src/infrastructure/logging/ConnectionHistoryStore.cpp
    src/infrastructure/logging/ConnectionHistoryStore.h
    src/infrastructure/logging/SessionLogWriter.cpp
    src/infrastructure/logging/SessionLogWriter.h
)

target_compile_features(ztermy_session_logging PUBLIC cxx_std_23)
target_include_directories(ztermy_session_logging PUBLIC src)
target_link_libraries(ztermy_session_logging PUBLIC Qt6::Core)

target_compile_features(ztermy_terminal_engine PUBLIC cxx_std_23)
target_include_directories(ztermy_terminal_engine PUBLIC src "${ZTERMY_GENERATED_DIRECTORY}")
target_link_libraries(ztermy_terminal_engine PRIVATE ghostty-vt-static)

add_library(ztermy_terminal_image_codec STATIC
    src/infrastructure/terminal/TerminalPngDecoder.cpp
    src/infrastructure/terminal/TerminalPngDecoder.h
)
target_compile_features(ztermy_terminal_image_codec PUBLIC cxx_std_23)
target_include_directories(ztermy_terminal_image_codec PUBLIC src)
target_link_libraries(ztermy_terminal_image_codec PUBLIC Qt6::Gui PRIVATE ghostty-vt-static)

add_library(ztermy_terminal_session STATIC
    src/application/terminal/LocalTerminalSession.cpp
    src/application/terminal/LocalTerminalPresentation.cpp
    src/application/terminal/LocalTerminalSession.h
    src/application/terminal/LocalShellTestIsolation.h
    src/application/terminal/WindowsLocalShellCatalog.cpp
    src/application/terminal/WindowsLocalShellCatalog.h
    src/application/terminal/PowerShellShellIntegration.cpp
    src/application/terminal/PowerShellShellIntegration.h
)

add_library(ztermy_ssh_session STATIC
    src/application/ssh/SshTerminalSession.cpp
    src/application/ssh/SshTerminalPresentation.cpp
    src/application/ssh/SshTerminalSession.h
    src/platform/windows/WindowsTerminalTextCodec.cpp
    src/platform/windows/WindowsTerminalTextCodec.h
)

add_library(ztermy_ssh_connection STATIC
    src/application/ssh/SshConnectionBootstrap.cpp
    src/application/ssh/SshConnectionBootstrap.h
    src/application/ssh/SshConnectionRequest.cpp
    src/application/ssh/SshConnectionRequest.h
)

include(cmake/SftpArchiveDependencies.cmake)
ztermy_add_archive_reader_dependencies()

add_library(ztermy_sftp_session STATIC
    src/application/sftp/SftpArchive.cpp
    src/application/sftp/SftpArchive.h
    src/application/sftp/ArchiveReader.cpp
    src/application/sftp/ArchiveReader.h
    src/application/sftp/LocalArchiveExtract.cpp
    src/application/sftp/LocalArchiveExtract.h
    src/application/sftp/PackedArchivePublish.cpp
    src/application/sftp/PackedArchivePublish.h
    src/application/sftp/PackedArchiveReceive.cpp
    src/application/sftp/PackedArchiveReceive.h
    src/application/sftp/PackedBatchManifest.cpp
    src/application/sftp/PackedBatchManifest.h
    src/application/sftp/PackedDownloadBatch.cpp
    src/application/sftp/PackedDownloadBatch.h
    src/application/sftp/PackedDownloadPlan.cpp
    src/application/sftp/PackedDownloadPlan.h
    src/application/sftp/SftpExtract.cpp
    src/application/sftp/SftpExtract.h
    src/platform/windows/WindowsArchiveConversion.cpp
    src/platform/windows/WindowsArchiveConversion.h
    src/application/sftp/SftpBrowsePane.cpp
    src/application/sftp/SftpBrowsePane.h
    src/application/sftp/TransferBatchCoordinator.cpp
    src/application/sftp/TransferredSourceTrees.cpp
    src/application/sftp/TransferredSourceTrees.h
    src/platform/windows/WindowsFileMove.cpp
    src/platform/windows/WindowsFileMove.h
    src/application/sftp/TransferBatchCoordinator.h
    src/application/sftp/TransferBatchMaterializer.cpp
    src/application/sftp/TransferBatchMaterializer.h
    src/application/sftp/SftpClient.cpp
    src/application/sftp/SftpFilenameCodec.cpp
    src/application/sftp/SftpClient.h
    src/application/sftp/SftpDirectoryModel.cpp
    src/application/sftp/SftpDirectoryModel.h
    src/application/sftp/SftpExternalEdit.cpp
    src/application/sftp/SftpExternalEdit.h
    src/application/sftp/SftpSession.cpp
    src/application/sftp/SftpRemoveTree.cpp
    src/application/sftp/SftpRemoveTree.h
    src/application/sftp/SftpSessionArchive.cpp
    src/application/sftp/SftpSessionExternalEdit.cpp
    src/platform/windows/WindowsExternalDocument.cpp
    src/platform/windows/WindowsExternalDocument.h
    src/application/sftp/SftpSessionTextEdit.cpp
    src/application/sftp/SftpSession.h
    src/application/sftp/SftpTextEdit.cpp
    src/application/sftp/SftpTextEdit.h
    src/application/sftp/TransferExecutor.cpp
    src/application/sftp/TransferExecutor.h
    src/application/sftp/LocalTransferExecutor.cpp
    src/application/sftp/TransferManager.cpp
    src/application/sftp/TransferManager.h
    src/application/sftp/TransferSourceAdapters.cpp
    src/application/sftp/TransferSourceAdapters.h
    src/infrastructure/sftp/TransferRecoveryStore.cpp
    src/infrastructure/sftp/TransferRecoveryStore.h
    src/infrastructure/sftp/TransferBatchRecoveryStore.cpp
    src/infrastructure/sftp/TransferBatchRecoveryStore.h
)

target_compile_features(ztermy_terminal_session PUBLIC cxx_std_23)
target_include_directories(ztermy_terminal_session PUBLIC src)
target_compile_definitions(ztermy_terminal_session PRIVATE
    NOMINMAX
    UNICODE
    WIN32_LEAN_AND_MEAN
    _UNICODE
)
target_link_libraries(ztermy_terminal_session
    PUBLIC
        ztermy_core_diagnostics
        ztermy_terminal_engine
    PRIVATE
        ztermy_terminal_transport
        Qt6::Core
)

target_compile_features(ztermy_ssh_session PUBLIC cxx_std_23)
target_include_directories(ztermy_ssh_session PUBLIC src)
target_compile_definitions(ztermy_ssh_session PRIVATE
    NOMINMAX
    UNICODE
    WIN32_LEAN_AND_MEAN
    _UNICODE
)
target_compile_features(ztermy_ssh_connection PUBLIC cxx_std_23)
target_include_directories(ztermy_ssh_connection PUBLIC src)
target_link_libraries(ztermy_ssh_connection
    PUBLIC
        ztermy_ssh_domain
        Qt6::Core
    PRIVATE
        ztermy_ssh_persistence
        ztermy_ssh_transport
)
target_compile_features(ztermy_sftp_session PUBLIC cxx_std_23)
target_compile_definitions(ztermy_sftp_session PRIVATE LIBARCHIVE_STATIC)
target_include_directories(ztermy_sftp_session PUBLIC src)
target_link_libraries(ztermy_sftp_session
    PUBLIC
        ztermy_sftp_domain
        ztermy_ssh_connection
        ztermy_ssh_transport
        Qt6::Core
    PRIVATE
        archive_static shell32 shlwapi ole32 uuid user32
)
target_link_libraries(ztermy_ssh_session
    PUBLIC
        ztermy_core_diagnostics
        ztermy_remote_telemetry
        ztermy_ssh_connection
        ztermy_ssh_domain
        ztermy_terminal_engine
        Qt6::Core
    PRIVATE
        ztermy_ssh_persistence
        ztermy_ssh_transport
)

add_library(ztermy_terminal_ui STATIC
    src/ui/WheelAcceleration.h
    src/ui/SplitHandleObserver.cpp
    src/ui/SplitHandleObserver.h
    src/platform/windows/WindowsTerminalInput.cpp
    src/platform/windows/WindowsTerminalInput.h
    src/ui/terminal/TerminalItem.cpp
    src/ui/terminal/TerminalItemBlink.cpp
    src/ui/terminal/TerminalItemPainting.cpp
    src/ui/terminal/TerminalFontPreview.cpp
    src/ui/terminal/TerminalFontPreview.h
    src/ui/terminal/TerminalRasterState.h
    src/ui/terminal/TerminalTextureUpload.cpp
    src/ui/terminal/TerminalTextureUpload.h
    src/ui/terminal/TerminalImagePainter.cpp
    src/ui/terminal/TerminalImagePainter.h
    src/ui/terminal/TerminalItem.h
    src/ui/terminal/TerminalKeywordHighlighter.cpp
    src/ui/terminal/TerminalKeywordHighlighter.h
    src/ui/terminal/TerminalQuickSelect.cpp
    src/ui/terminal/TerminalQuickSelect.h
    src/ui/terminal/TerminalRenderMetrics.cpp
    src/ui/terminal/TerminalRenderMetrics.h
    src/ui/terminal/TerminalRowReuseAnalysis.cpp
    src/ui/terminal/TerminalRowReuseAnalysis.h
    src/ui/terminal/TerminalTextLayout.cpp
    src/ui/terminal/TerminalTextLayout.h
)

add_library(ztermy_windows_clipboard STATIC
    src/platform/windows/WindowsFileClipboard.cpp
    src/platform/windows/WindowsFileClipboard.h
    src/platform/windows/WindowsProtectedClipboard.cpp
    src/platform/windows/WindowsProtectedClipboard.h
)
target_compile_features(ztermy_windows_clipboard PUBLIC cxx_std_23)
target_include_directories(ztermy_windows_clipboard PUBLIC src)
target_compile_definitions(ztermy_windows_clipboard PRIVATE
    NOMINMAX
    UNICODE
    WIN32_LEAN_AND_MEAN
    _UNICODE
)
target_link_libraries(ztermy_windows_clipboard
    PUBLIC
        Qt6::Core
        Qt6::Gui
    PRIVATE
        shell32
        user32
)

target_compile_features(ztermy_terminal_ui PUBLIC cxx_std_23)
target_link_libraries(ztermy_terminal_ui PRIVATE Qt6::GuiPrivate)
target_include_directories(ztermy_terminal_ui PUBLIC src)
target_link_libraries(ztermy_terminal_ui
    PUBLIC
        ztermy_core_diagnostics
        ztermy_terminal_engine
        Qt6::Core
        Qt6::Gui
    Qt6::Quick
    user32
)

add_library(ztermy_icon_rendering STATIC
    src/ui/icons/SvgIconImageProvider.cpp
    src/ui/icons/SvgIconImageProvider.h
)
target_compile_features(ztermy_icon_rendering PUBLIC cxx_std_23)
target_include_directories(ztermy_icon_rendering PUBLIC src)
target_link_libraries(ztermy_icon_rendering
    PUBLIC
        Qt6::Core
        Qt6::Gui
        Qt6::Quick
        Qt6::Svg
)

add_library(ztermy_application_controller STATIC
    src/application/AppControllerLaunch.cpp
    src/application/AppControllerLaunch.cpp
    src/application/AppController.cpp
    src/application/AppControllerSftpWorkspace.cpp
    src/application/AppControllerThemes.cpp
    src/application/AppControllerDefaults.cpp
    src/application/AppControllerTerminalStatus.cpp
    src/application/AppControllerWorkspaceTransfers.cpp
    src/application/AppControllerWorkspace.cpp
    src/application/ApplicationInstance.cpp
    src/application/ApplicationInstance.h
    src/application/workbench/RemoteShellHistoryReader.cpp
    src/application/workbench/RemoteShellHistoryReader.h
    src/application/AppController.h
    src/application/workbench/LocalFileBrowserController.cpp
    src/application/workbench/LocalFileBrowserController.h
)
target_compile_features(ztermy_application_controller PUBLIC cxx_std_23)
target_include_directories(ztermy_application_controller PUBLIC src)
target_compile_definitions(ztermy_application_controller PRIVATE
    NOMINMAX
    UNICODE
    WIN32_LEAN_AND_MEAN
    _UNICODE
)
target_link_libraries(ztermy_application_controller
    PRIVATE
        ztermy_ai_application
        ztermy_ai_context
        ztermy_ai_permission_store
        ztermy_ai_quick_message_store
        ztermy_ai_user_skill_catalog
        ztermy_application_actions
        ztermy_application_diagnostics
        ztermy_credential_vault
        ztermy_core_config
        ztermy_core_windowing
        ztermy_forwarding_persistence
        ztermy_forwarding_session
        ztermy_known_hosts_application
        ztermy_keychain_application
        ztermy_ssh_persistence
        ztermy_ssh_session
        ztermy_sftp_session
        ztermy_session_logging
        ztermy_terminal_session
        ztermy_terminal_transport
        ztermy_terminal_ui
        ztermy_windows_clipboard
        ztermy_workbench_persistence
        Qt6::Core
        Qt6::Gui
)
if(MSVC)
    target_compile_options(ztermy_application_controller PRIVATE
        /permissive-
        /utf-8
        /W4
        /Zc:__cplusplus
    )
endif()

add_library(ztermy_explorer_command MODULE src/platform/windows/ExplorerCommand.cpp src/platform/windows/ExplorerCommand.def)
set(ZTERMY_EXPLORER_ICON_NAMES terminal brand-powershell brand-powershell shell-cmd brand-git shell-nushell brand-linux)
set(ZTERMY_EXPLORER_ICON_RESOURCES "#include <windows.h>\n")
set(ZTERMY_EXPLORER_ICON_FILES)
set(ZTERMY_EXPLORER_ICON_ID 101)
foreach(icon_name IN LISTS ZTERMY_EXPLORER_ICON_NAMES)
    set(icon_source "${CMAKE_CURRENT_SOURCE_DIR}/resources/icons/${icon_name}.svg")
    set(icon_output "${ZTERMY_GENERATED_DIRECTORY}/explorer/${ZTERMY_EXPLORER_ICON_ID}.ico")
    add_custom_command(OUTPUT "${icon_output}"
        COMMAND "$<TARGET_FILE:ztermy_windows_icon_generator>" "${icon_source}" "${icon_source}"
                "${icon_output}" "${ZTERMY_GENERATED_DIRECTORY}/explorer/${ZTERMY_EXPLORER_ICON_ID}" "#7651ac"
        DEPENDS ztermy_windows_icon_generator "${icon_source}"
        COMMENT "Generating native Explorer Shell icon ${icon_name}"
        VERBATIM)
    list(APPEND ZTERMY_EXPLORER_ICON_FILES "${icon_output}")
    string(APPEND ZTERMY_EXPLORER_ICON_RESOURCES "${ZTERMY_EXPLORER_ICON_ID} ICON \"${icon_output}\"\n")
    math(EXPR ZTERMY_EXPLORER_ICON_ID "${ZTERMY_EXPLORER_ICON_ID} + 1")
endforeach()
file(GENERATE OUTPUT "${ZTERMY_GENERATED_DIRECTORY}/explorer-icons.rc" CONTENT "${ZTERMY_EXPLORER_ICON_RESOURCES}")
set_source_files_properties("${ZTERMY_GENERATED_DIRECTORY}/explorer-icons.rc"
    PROPERTIES OBJECT_DEPENDS "${ZTERMY_EXPLORER_ICON_FILES}")
target_sources(ztermy_explorer_command PRIVATE "${ZTERMY_GENERATED_DIRECTORY}/explorer-icons.rc")
target_include_directories(ztermy_explorer_command PRIVATE src)
target_compile_features(ztermy_explorer_command PRIVATE cxx_std_23)
target_compile_definitions(ztermy_explorer_command PRIVATE UNICODE _UNICODE WIN32_LEAN_AND_MEAN NOMINMAX)
target_link_libraries(ztermy_explorer_command PRIVATE shell32 shlwapi ole32 uuid user32)
set_target_properties(ztermy_explorer_command PROPERTIES
    AUTOMOC OFF AUTOUIC OFF AUTORCC OFF
    OUTPUT_NAME "ztermy-explorer-command"
    MSVC_RUNTIME_LIBRARY "MultiThreaded"
)
if(MSVC)
    target_compile_options(ztermy_explorer_command PRIVATE /W4 /permissive- /utf-8 /EHsc)
endif()

qt_add_executable(ztermy WIN32
    src/main.cpp
    src/ui/ApplicationInfo.cpp
    src/ui/ApplicationInfo.h
    src/ui/SftpFileClipboard.cpp
    src/ui/SftpFileClipboard.h
    src/ui/SftpInternalClipboard.cpp
    src/ui/SftpInternalClipboard.h
    src/ui/TerminalTabListModel.cpp
    src/ui/TerminalTabListModel.h
    src/ui/WindowStatusRuntimeSmoke.cpp
    src/ui/AiMemoryDiagnostics.h
    src/application/FontCatalog.cpp
    src/application/FontCatalog.h
    src/application/LocalizationManager.cpp
    src/application/LocalizationManager.h
    src/core/logging/Logging.cpp
    src/core/logging/Logging.h
    src/platform/windows/CrashDiagnostics.cpp
    src/platform/windows/CrashDiagnostics.h
    src/platform/windows/DetachedWindowNativeFrame.cpp
    src/platform/windows/DetachedWindowNativeFrame.h
    src/platform/windows/NativeWindow.cpp
    src/platform/windows/NativeWindowPreferences.cpp
    src/platform/windows/NativeWindow.h
    src/platform/windows/WindowsTaskbarIdentity.cpp
    src/platform/windows/WindowsTaskbarIdentity.h
    src/platform/windows/WindowsGlobalShortcut.cpp
    src/platform/windows/WindowsGlobalShortcut.h
    src/platform/windows/WindowHitTest.cpp
    src/platform/windows/WindowHitTest.h
    src/platform/windows/WindowsUiSettings.cpp
    src/platform/windows/WindowsUiSettings.h
    src/ui/WindowControl.cpp
    src/ui/WindowControl.h
    resources/windows/ztermy.manifest
    "${ZTERMY_GENERATED_DIRECTORY}/ztermy.rc"
)
add_dependencies(ztermy ztermy_branding_assets)

set_source_files_properties(
    resources/branding/ztermy-app-icon.svg
    PROPERTIES QT_RESOURCE_ALIAS app-icon.svg
)
set_source_files_properties(
    resources/branding/ztermy-app-icon-small.svg
    PROPERTIES QT_RESOURCE_ALIAS app-icon-small.svg
)
set_source_files_properties(
    resources/branding/ztermy-lockup-horizontal.svg
    PROPERTIES QT_RESOURCE_ALIAS lockup-horizontal.svg
)
set_source_files_properties(
    resources/branding/ztermy-lockup-about.svg
    PROPERTIES QT_RESOURCE_ALIAS lockup-about.svg
)
qt_add_resources(ztermy ztermy_branding
    PREFIX "/ztermy/branding"
    FILES
        resources/branding/ztermy-app-icon.svg
        resources/branding/ztermy-app-icon-small.svg
        resources/branding/ztermy-lockup-horizontal.svg
        resources/branding/ztermy-lockup-about.svg
)

set(ZTERMY_INTERFACE_ICON_FILES
    resources/icons/appearance.svg
    resources/icons/bookmark.svg
    resources/icons/application.svg
    resources/icons/check.svg
    resources/icons/chevron-down.svg
    resources/icons/chevron-left.svg
    resources/icons/chevron-right.svg
    resources/icons/chevron-up.svg
    resources/icons/close.svg
    resources/icons/commands.svg
    resources/icons/cpu.svg
    resources/icons/compose.svg
    resources/icons/copy.svg
    resources/icons/download.svg
    resources/icons/disk.svg
    resources/icons/edit.svg
    resources/icons/eye-off.svg
    resources/icons/eye.svg
    resources/icons/external-link.svg
    resources/icons/file.svg
    resources/icons/folder.svg
    resources/icons/follow.svg
    resources/icons/history.svg
    resources/icons/highlight.svg
    resources/icons/home.svg
    resources/icons/hosts.svg
    resources/icons/key.svg
    resources/icons/lock.svg
    resources/icons/list.svg
    resources/icons/grip.svg
    resources/icons/memory.svg
    resources/icons/locate.svg
    resources/icons/minus.svg
    resources/icons/more.svg
    resources/icons/new-folder.svg
    resources/icons/new-file.svg
    resources/icons/network.svg
    resources/icons/play.svg
    resources/icons/pause.svg
    resources/icons/paste.svg
    resources/icons/pin.svg
    resources/icons/pin-tab.svg
    resources/icons/pin-window.svg
    resources/icons/plus.svg
    resources/icons/refresh.svg
    resources/icons/save.svg
    resources/icons/search.svg
    resources/icons/select-visible.svg
    resources/icons/security.svg
    resources/icons/settings.svg
    resources/icons/shortcuts.svg
    resources/icons/split-horizontal.svg
    resources/icons/split-vertical.svg
    resources/icons/swap-horizontal.svg
    resources/icons/terminal.svg
    resources/icons/brand-apple.svg
    resources/icons/brand-debian.svg
    resources/icons/brand-docker.svg
    resources/icons/brand-github.svg
    resources/icons/brand-redhat.svg
    resources/icons/brand-ubuntu.svg
    resources/icons/brand-windows.svg
    resources/icons/brand-archlinux.svg
    resources/icons/brand-fedora.svg
    resources/icons/brand-opensuse.svg
    resources/icons/brand-alpine.svg
    resources/icons/brand-linux.svg
    resources/icons/shell-nushell.svg
    resources/icons/shell-bash.svg
    resources/icons/shell-zsh.svg
    resources/icons/brand-powershell.svg
    resources/icons/brand-git.svg
    resources/icons/shell-cmd.svg
    resources/icons/cloud.svg
    resources/icons/database.svg
    resources/icons/device-desktop.svg
    resources/icons/router.svg
    resources/icons/server.svg
    resources/icons/world.svg
    resources/icons/transfer.svg
    resources/icons/tree.svg
    resources/icons/trash.svg
    resources/icons/upload.svg
    resources/icons/user.svg
    resources/icons/warning.svg
    resources/icons/activity.svg
    resources/icons/ai.svg
    resources/icons/window-close.svg
    resources/icons/window-maximize.svg
    resources/icons/window-minimize.svg
    resources/icons/window-restore.svg
)
foreach(icon_file IN LISTS ZTERMY_INTERFACE_ICON_FILES)
    get_filename_component(icon_filename "${icon_file}" NAME)
    set_source_files_properties(
        "${icon_file}"
        PROPERTIES QT_RESOURCE_ALIAS "${icon_filename}"
    )
endforeach()
qt_add_resources(ztermy ztermy_interface_icons
    PREFIX "/ztermy/icons"
    FILES ${ZTERMY_INTERFACE_ICON_FILES}
)

qt_add_resources(ztermy ztermy_icon_notices
    PREFIX "/ztermy/licenses"
    FILES resources/third-party/Tabler-Icons-NOTICE.txt resources/third-party/Simple-Icons-NOTICE.txt
)

set_source_files_properties("${ZTERMY_SFTP_ARCHIVE_NOTICE}" PROPERTIES QT_RESOURCE_ALIAS "Sftp-Archive-NOTICES.txt")
qt_add_resources(ztermy ztermy_archive_notices
    PREFIX "/ztermy/licenses"
    FILES "${ZTERMY_SFTP_ARCHIVE_NOTICE}"
)

set_source_files_properties(
    src/ui/qml/ActionButton.qml
    PROPERTIES QT_RESOURCE_ALIAS ActionButton.qml
)
set_source_files_properties(
    src/ui/qml/AppTextField.qml
    PROPERTIES QT_RESOURCE_ALIAS AppTextField.qml
)
set_source_files_properties(
    src/ui/qml/EditableSuggestionField.qml
    PROPERTIES QT_RESOURCE_ALIAS EditableSuggestionField.qml
)
set_source_files_properties(
    src/ui/qml/AppCheckBox.qml
    PROPERTIES QT_RESOURCE_ALIAS AppCheckBox.qml
)
set_source_files_properties(
    src/ui/qml/AppComboBox.qml
    PROPERTIES QT_RESOURCE_ALIAS AppComboBox.qml
)
set_source_files_properties(
    src/ui/qml/AppIcon.qml
    PROPERTIES QT_RESOURCE_ALIAS AppIcon.qml
)
set_source_files_properties(
    src/ui/qml/BrandIcon.qml
    PROPERTIES QT_RESOURCE_ALIAS BrandIcon.qml
)
set_source_files_properties(
    src/ui/qml/AppMenu.qml
    PROPERTIES QT_RESOURCE_ALIAS AppMenu.qml
)
set_source_files_properties(
    src/ui/qml/AppMenuItem.qml
    PROPERTIES QT_RESOURCE_ALIAS AppMenuItem.qml
)
set_source_files_properties(
    src/ui/qml/AppMenuSeparator.qml
    PROPERTIES QT_RESOURCE_ALIAS AppMenuSeparator.qml
)
set_source_files_properties(
    src/ui/qml/AppSlider.qml
    PROPERTIES QT_RESOURCE_ALIAS AppSlider.qml
)
set_source_files_properties(
    src/ui/qml/AppSpinBox.qml
    PROPERTIES QT_RESOURCE_ALIAS AppSpinBox.qml
)
set_source_files_properties(src/ui/qml/AppDecimalSpinBox.qml PROPERTIES QT_RESOURCE_ALIAS AppDecimalSpinBox.qml)
set_source_files_properties(src/ui/qml/TerminalFontSample.qml PROPERTIES QT_RESOURCE_ALIAS TerminalFontSample.qml)
set_source_files_properties(
    src/ui/qml/AppSwitch.qml
    PROPERTIES QT_RESOURCE_ALIAS AppSwitch.qml
)
set_source_files_properties(
    src/ui/qml/AppToolTip.qml
    PROPERTIES QT_RESOURCE_ALIAS AppToolTip.qml
)
set_source_files_properties(src/ui/qml/AppIconButton.qml PROPERTIES QT_RESOURCE_ALIAS AppIconButton.qml)
set_source_files_properties(src/ui/qml/SidePanelSurface.qml PROPERTIES QT_RESOURCE_ALIAS SidePanelSurface.qml)
set_source_files_properties(src/ui/qml/SidePanelPage.qml PROPERTIES QT_RESOURCE_ALIAS SidePanelPage.qml)
set_source_files_properties(src/ui/qml/AppSideDrawer.qml PROPERTIES QT_RESOURCE_ALIAS AppSideDrawer.qml)
set_source_files_properties(src/ui/qml/ResizeSnap.qml PROPERTIES QT_RESOURCE_ALIAS ResizeSnap.qml)
set_source_files_properties(src/ui/qml/PaneDragSurface.qml PROPERTIES QT_RESOURCE_ALIAS PaneDragSurface.qml)
set_source_files_properties(src/ui/qml/ResizeGrip.qml PROPERTIES QT_RESOURCE_ALIAS ResizeGrip.qml)
set_source_files_properties(src/ui/qml/AppSplitView.qml PROPERTIES QT_RESOURCE_ALIAS AppSplitView.qml)
set_source_files_properties(
    src/ui/qml/CaptionButton.qml
    PROPERTIES QT_RESOURCE_ALIAS CaptionButton.qml
)
set_source_files_properties(
    src/ui/qml/ConfirmationDialog.qml
    PROPERTIES QT_RESOURCE_ALIAS ConfirmationDialog.qml
)
set_source_files_properties(src/ui/qml/MultilinePasteDialog.qml PROPERTIES QT_RESOURCE_ALIAS MultilinePasteDialog.qml)
set_source_files_properties(
    src/ui/qml/ThemeSettings.qml
    PROPERTIES QT_RESOURCE_ALIAS ThemeSettings.qml
)
set_source_files_properties(
    src/ui/qml/ThemeWindowPreview.qml
    PROPERTIES QT_RESOURCE_ALIAS ThemeWindowPreview.qml
)
set_source_files_properties(
    src/ui/qml/CommandPalette.qml
    PROPERTIES QT_RESOURCE_ALIAS CommandPalette.qml
)
set_source_files_properties(
    src/ui/qml/Main.qml
    PROPERTIES QT_RESOURCE_ALIAS Main.qml
)
set_source_files_properties(
    src/ui/qml/KeyboardAction.qml
    PROPERTIES QT_RESOURCE_ALIAS KeyboardAction.qml
)
set_source_files_properties(
    src/ui/qml/SettingsPane.qml
    PROPERTIES QT_RESOURCE_ALIAS SettingsPane.qml
)
set_source_files_properties(
    src/ui/qml/AboutSettingsPage.qml
    PROPERTIES QT_RESOURCE_ALIAS AboutSettingsPage.qml
)
set_source_files_properties(
    src/ui/qml/CredentialStorageChoices.js
    PROPERTIES QT_RESOURCE_ALIAS CredentialStorageChoices.js
)
set_source_files_properties(
    src/ui/qml/SftpBrowser.qml
    PROPERTIES QT_RESOURCE_ALIAS SftpBrowser.qml
)
set_source_files_properties(
    src/ui/qml/SftpPermissionsDialog.qml
    PROPERTIES QT_RESOURCE_ALIAS SftpPermissionsDialog.qml
)
set_source_files_properties(
    src/ui/qml/SftpSidebarEntryActions.qml
    PROPERTIES QT_RESOURCE_ALIAS SftpSidebarEntryActions.qml
)
set_source_files_properties(
    src/ui/qml/SftpUploadDropArea.qml
    PROPERTIES QT_RESOURCE_ALIAS SftpUploadDropArea.qml
)
set_source_files_properties(
    src/ui/qml/SftpWorkspacePane.qml
    PROPERTIES QT_RESOURCE_ALIAS SftpWorkspacePane.qml
)
set_source_files_properties(
    src/ui/qml/SftpWorkspaceRemotePane.qml
    PROPERTIES QT_RESOURCE_ALIAS SftpWorkspaceRemotePane.qml
)
set_source_files_properties(
    src/ui/qml/SftpWorkspaceRemoteViewMenu.qml
    PROPERTIES QT_RESOURCE_ALIAS SftpWorkspaceRemoteViewMenu.qml
)
set_source_files_properties(
    src/ui/qml/SftpEntryNamePopup.qml
    PROPERTIES QT_RESOURCE_ALIAS SftpEntryNamePopup.qml
)
set_source_files_properties(
    src/ui/qml/SftpPathBar.qml
    PROPERTIES QT_RESOURCE_ALIAS SftpPathBar.qml
)
set_source_files_properties(
    src/ui/qml/SftpRemoteDeletionDialog.qml
    PROPERTIES QT_RESOURCE_ALIAS SftpRemoteDeletionDialog.qml
)
set_source_files_properties(
    src/ui/qml/SftpTextPreviewDialog.qml
    PROPERTIES QT_RESOURCE_ALIAS SftpTextPreviewDialog.qml
)
set_source_files_properties(
    src/ui/qml/SftpTextEditDialog.qml
    PROPERTIES QT_RESOURCE_ALIAS SftpTextEditDialog.qml
)
set_source_files_properties(
    src/ui/qml/SftpArchiveDialog.qml
    PROPERTIES QT_RESOURCE_ALIAS SftpArchiveDialog.qml
)
set_source_files_properties(
    src/ui/qml/SftpClipboardUploadDialog.qml
    PROPERTIES QT_RESOURCE_ALIAS SftpClipboardUploadDialog.qml
)
set_source_files_properties(
    src/ui/qml/SftpSidebarPickers.qml
    PROPERTIES QT_RESOURCE_ALIAS SftpSidebarPickers.qml
)
set_source_files_properties(
    src/ui/qml/SftpLocalUploadPicker.qml
    PROPERTIES QT_RESOURCE_ALIAS SftpLocalUploadPicker.qml
)
set_source_files_properties(
    src/ui/qml/SftpExternalEditDialog.qml
    PROPERTIES QT_RESOURCE_ALIAS SftpExternalEditDialog.qml
)
set_source_files_properties(
    src/ui/qml/ShortcutSettings.qml
    PROPERTIES QT_RESOURCE_ALIAS ShortcutSettings.qml
)
set_source_files_properties(
    src/ui/qml/ReleaseIdentityCard.qml
    PROPERTIES QT_RESOURCE_ALIAS ReleaseIdentityCard.qml
)
set_source_files_properties(
    src/ui/qml/SettingsCategoryRail.qml
    PROPERTIES QT_RESOURCE_ALIAS SettingsCategoryRail.qml
)
set_source_files_properties(
    src/ui/qml/SettingsCategoryButton.qml
    PROPERTIES QT_RESOURCE_ALIAS SettingsCategoryButton.qml
)
set_source_files_properties(
    src/ui/qml/SettingsRowLabel.qml
    PROPERTIES QT_RESOURCE_ALIAS SettingsRowLabel.qml
)
set_source_files_properties(
    src/ui/qml/SectionCard.qml
    PROPERTIES QT_RESOURCE_ALIAS SectionCard.qml
)
set_source_files_properties(
    src/ui/qml/AppSurface.qml
    PROPERTIES QT_RESOURCE_ALIAS AppSurface.qml
)
set_source_files_properties(
    src/ui/qml/SideNavigationItem.qml
    PROPERTIES QT_RESOURCE_ALIAS SideNavigationItem.qml
)
set_source_files_properties(
    src/ui/qml/StatusMessage.qml
    PROPERTIES QT_RESOURCE_ALIAS StatusMessage.qml
)
set_source_files_properties(
    src/ui/qml/StatePanel.qml
    PROPERTIES QT_RESOURCE_ALIAS StatePanel.qml
)
set_source_files_properties(
    src/ui/qml/HostConnectionPane.qml
    PROPERTIES QT_RESOURCE_ALIAS HostConnectionPane.qml
)
set_source_files_properties(
    src/ui/qml/PortForwardingPane.qml
    PROPERTIES QT_RESOURCE_ALIAS PortForwardingPane.qml
)
set_source_files_properties(
    src/ui/qml/HostKeyPrompt.qml
    PROPERTIES QT_RESOURCE_ALIAS HostKeyPrompt.qml
)
set_source_files_properties(
    src/ui/qml/Theme.qml
    PROPERTIES
        QT_QML_SINGLETON_TYPE TRUE
        QT_RESOURCE_ALIAS Theme.qml
)
set_source_files_properties(
    src/ui/qml/Motion.qml
    PROPERTIES
        QT_QML_SINGLETON_TYPE TRUE
        QT_RESOURCE_ALIAS Motion.qml
)
set_source_files_properties(
    src/ui/qml/MotionColor.qml
    PROPERTIES QT_RESOURCE_ALIAS MotionColor.qml
)
set_source_files_properties(
    src/ui/qml/MotionFeedback.qml
    PROPERTIES QT_RESOURCE_ALIAS MotionFeedback.qml
)
set_source_files_properties(
    src/ui/qml/MotionRelocate.qml
    PROPERTIES QT_RESOURCE_ALIAS MotionRelocate.qml
)
set_source_files_properties(
    src/ui/qml/MotionEnter.qml
    PROPERTIES QT_RESOURCE_ALIAS MotionEnter.qml
)
set_source_files_properties(
    src/ui/qml/MotionExit.qml
    PROPERTIES QT_RESOURCE_ALIAS MotionExit.qml
)
set_source_files_properties(
    src/ui/qml/MotionReveal.qml
    PROPERTIES QT_RESOURCE_ALIAS MotionReveal.qml
)
set_source_files_properties(
    src/ui/qml/TerminalTabAction.qml
    PROPERTIES QT_RESOURCE_ALIAS TerminalTabAction.qml
)
set_source_files_properties(
    src/ui/qml/TerminalRenameDialog.qml
    PROPERTIES QT_RESOURCE_ALIAS TerminalRenameDialog.qml
)
set_source_files_properties(src/ui/qml/LaunchAuthenticationDialog.qml
    PROPERTIES QT_RESOURCE_ALIAS LaunchAuthenticationDialog.qml)
set_source_files_properties(
    src/ui/qml/TerminalSearchBar.qml
    PROPERTIES QT_RESOURCE_ALIAS TerminalSearchBar.qml
)
set_source_files_properties(
    src/ui/qml/HostProfileNameField.qml
    PROPERTIES QT_RESOURCE_ALIAS HostProfileNameField.qml
)
set_source_files_properties(
    src/ui/qml/TitleTabOverflow.qml
    PROPERTIES QT_RESOURCE_ALIAS TitleTabOverflow.qml
)
set_source_files_properties(
    src/ui/qml/TerminalSessionStateOverlay.qml
    PROPERTIES QT_RESOURCE_ALIAS TerminalSessionStateOverlay.qml
)
set_source_files_properties(
    src/ui/qml/RemoteTelemetryStrip.qml
    PROPERTIES QT_RESOURCE_ALIAS RemoteTelemetryStrip.qml
)
set_source_files_properties(
    src/ui/qml/TelemetrySparkline.qml
    PROPERTIES QT_RESOURCE_ALIAS TelemetrySparkline.qml
)
set_source_files_properties(
    src/ui/qml/AiAssistantPane.qml
    PROPERTIES QT_RESOURCE_ALIAS AiAssistantPane.qml
)
set_source_files_properties(
    src/ui/qml/MarkdownMessage.qml
    PROPERTIES QT_RESOURCE_ALIAS MarkdownMessage.qml
)
set_source_files_properties(
    src/ui/qml/ScriptEditor.qml
    PROPERTIES QT_RESOURCE_ALIAS ScriptEditor.qml
)
set_source_files_properties(
    src/ui/qml/ScriptRunPane.qml
    PROPERTIES QT_RESOURCE_ALIAS ScriptRunPane.qml
)
set_source_files_properties(
    src/ui/qml/ScriptActionDialog.qml
    PROPERTIES QT_RESOURCE_ALIAS ScriptActionDialog.qml
)
set_source_files_properties(
    src/ui/qml/TerminalWorkbench.qml
    PROPERTIES QT_RESOURCE_ALIAS TerminalWorkbench.qml
)
set_source_files_properties(
    src/ui/qml/TerminalComposer.qml
    PROPERTIES QT_RESOURCE_ALIAS TerminalComposer.qml
)
set_source_files_properties(
    src/ui/qml/TerminalKeywordPopover.qml
    PROPERTIES QT_RESOURCE_ALIAS TerminalKeywordPopover.qml
)
set_source_files_properties(
    src/ui/qml/TerminalSessionSettingsPopover.qml
    PROPERTIES QT_RESOURCE_ALIAS TerminalSessionSettingsPopover.qml
)
set_source_files_properties(
    src/ui/qml/TerminalRecordingPopover.qml
    PROPERTIES QT_RESOURCE_ALIAS TerminalRecordingPopover.qml
)
set_source_files_properties(
    src/ui/qml/TransferCenter.qml
    PROPERTIES QT_RESOURCE_ALIAS TransferCenter.qml
)
set_source_files_properties(
    src/ui/qml/TransferToast.qml
    PROPERTIES QT_RESOURCE_ALIAS TransferToast.qml
)
set_source_files_properties(
    src/ui/qml/ActionToast.qml
    PROPERTIES QT_RESOURCE_ALIAS ActionToast.qml
)

set_source_files_properties(src/ui/qml/TerminalPaneToolbar.qml PROPERTIES QT_RESOURCE_ALIAS TerminalPaneToolbar.qml)
set_source_files_properties(src/ui/qml/PaneFocusEdges.qml PROPERTIES QT_RESOURCE_ALIAS PaneFocusEdges.qml)
set_source_files_properties(src/ui/qml/DetachedTerminalWindow.qml PROPERTIES QT_RESOURCE_ALIAS DetachedTerminalWindow.qml)
set_source_files_properties(src/ui/qml/TerminalWindowCoordinator.qml PROPERTIES QT_RESOURCE_ALIAS TerminalWindowCoordinator.qml)
set_source_files_properties(src/ui/qml/WindowBehaviorSettings.qml PROPERTIES QT_RESOURCE_ALIAS WindowBehaviorSettings.qml)
set_source_files_properties(src/ui/qml/AiToolHeader.qml PROPERTIES QT_RESOURCE_ALIAS AiToolHeader.qml)
set_source_files_properties(src/ui/qml/SettingsDiagnosticsCard.qml PROPERTIES QT_RESOURCE_ALIAS SettingsDiagnosticsCard.qml)
set_source_files_properties(src/ui/qml/WindowsIntegrationSettings.qml PROPERTIES QT_RESOURCE_ALIAS WindowsIntegrationSettings.qml)
set_source_files_properties(src/ui/qml/WindowsIntegrationSettings.qml PROPERTIES QT_RESOURCE_ALIAS WindowsIntegrationSettings.qml)
set_source_files_properties(src/ui/qml/TitleWindowActions.qml PROPERTIES QT_RESOURCE_ALIAS TitleWindowActions.qml)
set_source_files_properties(src/ui/qml/TitleTab.qml PROPERTIES QT_RESOURCE_ALIAS TitleTab.qml)
set_source_files_properties(src/ui/qml/TitleChromeAction.qml PROPERTIES QT_RESOURCE_ALIAS TitleChromeAction.qml)
set_source_files_properties(src/ui/qml/SessionStatusDot.qml PROPERTIES QT_RESOURCE_ALIAS SessionStatusDot.qml)
set_source_files_properties(src/ui/qml/DragPreview.qml PROPERTIES QT_RESOURCE_ALIAS DragPreview.qml)
set_source_files_properties(src/ui/qml/NativeDragPreview.qml PROPERTIES QT_RESOURCE_ALIAS NativeDragPreview.qml)
set_source_files_properties(src/ui/qml/TerminalNewMenu.qml PROPERTIES QT_RESOURCE_ALIAS TerminalNewMenu.qml)
set_source_files_properties(src/ui/qml/SavedHostConnection.qml PROPERTIES QT_RESOURCE_ALIAS SavedHostConnection.qml)
set_source_files_properties(src/ui/qml/DropTargetIndicator.qml PROPERTIES QT_RESOURCE_ALIAS DropTargetIndicator.qml)

qt_add_qml_module(ztermy
    URI Ztermy
    VERSION 1.0
    DEPENDENCIES
        QtQuick
    QML_FILES
        src/ui/qml/ActionButton.qml
        src/ui/qml/AiAssistantPane.qml
        src/ui/qml/MarkdownMessage.qml
        src/ui/qml/AppCheckBox.qml
        src/ui/qml/AppComboBox.qml
        src/ui/qml/AppIcon.qml
        src/ui/qml/AppIconButton.qml
        src/ui/qml/SidePanelSurface.qml
        src/ui/qml/SidePanelPage.qml
        src/ui/qml/AppSideDrawer.qml
        src/ui/qml/ResizeSnap.qml
        src/ui/qml/PaneDragSurface.qml
        src/ui/qml/ResizeGrip.qml
        src/ui/qml/AppSplitView.qml
        src/ui/qml/BrandIcon.qml
        src/ui/qml/AppMenu.qml
        src/ui/qml/AppMenuItem.qml
        src/ui/qml/AppMenuSeparator.qml
        src/ui/qml/AppSlider.qml
        src/ui/qml/AppSpinBox.qml
        src/ui/qml/AppDecimalSpinBox.qml
        src/ui/qml/TerminalFontSample.qml
        src/ui/qml/AppSwitch.qml
        src/ui/qml/AppTextField.qml
        src/ui/qml/AppToolTip.qml
        src/ui/qml/EditableSuggestionField.qml
        src/ui/qml/CaptionButton.qml
        src/ui/qml/ConfirmationDialog.qml
        src/ui/qml/MultilinePasteDialog.qml
        src/ui/qml/ThemeSettings.qml
        src/ui/qml/ThemeWindowPreview.qml
        src/ui/qml/CommandPalette.qml
        src/ui/qml/FontPicker.qml
        src/ui/qml/HostConnectionPane.qml
        src/ui/qml/PortForwardingPane.qml
        src/ui/qml/HostKeyPrompt.qml
        src/ui/qml/KeyboardAction.qml
        src/ui/qml/LocalFilesPane.qml
        src/ui/qml/Main.qml
        src/ui/qml/ReleaseIdentityCard.qml
        src/ui/qml/RemoteTelemetryStrip.qml
        src/ui/qml/ScriptEditor.qml
        src/ui/qml/ScriptRunPane.qml
        src/ui/qml/ScriptActionDialog.qml
        src/ui/qml/AppSurface.qml
        src/ui/qml/Motion.qml
        src/ui/qml/MotionColor.qml
        src/ui/qml/MotionFeedback.qml
        src/ui/qml/MotionRelocate.qml
        src/ui/qml/MotionEnter.qml
        src/ui/qml/MotionExit.qml
        src/ui/qml/MotionReveal.qml
        src/ui/qml/SectionCard.qml
        src/ui/qml/SettingsCategoryRail.qml
        src/ui/qml/SettingsCategoryButton.qml
        src/ui/qml/SettingsRowLabel.qml
        src/ui/qml/SettingsPane.qml
        src/ui/qml/AboutSettingsPage.qml
        src/ui/qml/CredentialStorageChoices.js
        src/ui/qml/SftpBrowser.qml
        src/ui/qml/SftpPermissionsDialog.qml
        src/ui/qml/SftpSidebarEntryActions.qml
        src/ui/qml/SftpUploadDropArea.qml
        src/ui/qml/SftpWorkspacePane.qml
        src/ui/qml/SftpWorkspaceRemotePane.qml
        src/ui/qml/SftpWorkspaceRemoteViewMenu.qml
        src/ui/qml/SftpEntryNamePopup.qml
        src/ui/qml/SftpPathBar.qml
        src/ui/qml/SftpRemoteDeletionDialog.qml
        src/ui/qml/SftpTextPreviewDialog.qml
        src/ui/qml/SftpTextEditDialog.qml
        src/ui/qml/SftpExternalEditDialog.qml
        src/ui/qml/SftpArchiveDialog.qml
        src/ui/qml/SftpClipboardUploadDialog.qml
        src/ui/qml/SftpSidebarPickers.qml
        src/ui/qml/SftpLocalUploadPicker.qml
        src/ui/qml/ShortcutSettings.qml
        src/ui/qml/SideNavigationItem.qml
        src/ui/qml/StatePanel.qml
        src/ui/qml/StatusMessage.qml
        src/ui/qml/TerminalTabAction.qml
        src/ui/qml/TerminalRenameDialog.qml
        src/ui/qml/LaunchAuthenticationDialog.qml
        src/ui/qml/HostProfileNameField.qml
        src/ui/qml/TerminalSearchBar.qml
        src/ui/qml/TitleTabOverflow.qml
        src/ui/qml/TerminalSessionStateOverlay.qml
        src/ui/qml/TelemetrySparkline.qml
        src/ui/qml/TerminalComposer.qml
        src/ui/qml/TerminalKeywordPopover.qml
        src/ui/qml/TerminalSessionSettingsPopover.qml
        src/ui/qml/TerminalSplitNode.qml
        src/ui/qml/TerminalPaneToolbar.qml
        src/ui/qml/PaneFocusEdges.qml
        src/ui/qml/DetachedTerminalWindow.qml
        src/ui/qml/TerminalWindowCoordinator.qml
        src/ui/qml/WindowBehaviorSettings.qml
        src/ui/qml/AiToolHeader.qml
        src/ui/qml/SettingsDiagnosticsCard.qml
        src/ui/qml/WindowsIntegrationSettings.qml
        src/ui/qml/TitleWindowActions.qml
        src/ui/qml/TitleTab.qml
        src/ui/qml/TitleChromeAction.qml
        src/ui/qml/SessionStatusDot.qml
        src/ui/qml/DragPreview.qml
        src/ui/qml/NativeDragPreview.qml
        src/ui/qml/TerminalNewMenu.qml
        src/ui/qml/SavedHostConnection.qml
        src/ui/qml/DropTargetIndicator.qml
        src/ui/qml/TerminalRecordingPopover.qml
        src/ui/qml/TerminalWorkbench.qml
        src/ui/qml/TransferCenter.qml
        src/ui/qml/TransferToast.qml
        src/ui/qml/ActionToast.qml
        src/ui/qml/TerminalNotificationToast.qml
        src/ui/qml/WorkspaceCredentialsPane.qml
        src/ui/qml/WorkspaceKnownHostsPane.qml
        src/ui/qml/WorkspaceLogsPane.qml
        src/ui/qml/WorkspaceProxiesPane.qml
        src/ui/qml/WorkspaceScriptsPane.qml
        src/ui/qml/Theme.qml
)

set(ZTERMY_TRANSLATION_FILES
    "${CMAKE_CURRENT_SOURCE_DIR}/translations/ztermy_zh_CN.ts"
)
qt_add_translations(ztermy
    SOURCE_TARGETS
        ztermy
        ztermy_application_controller
        ztermy_known_hosts_application
        ztermy_keychain_application
        ztermy_session_logging
        ztermy_terminal_session
        ztermy_ssh_session
        ztermy_terminal_ui
        ztermy_application_actions
        ztermy_application_diagnostics
        ztermy_ai_provider
    TS_FILES ${ZTERMY_TRANSLATION_FILES}
    RESOURCE_PREFIX "/i18n"
    LUPDATE_OPTIONS -no-obsolete
    LRELEASE_OPTIONS -nounfinished
    NO_GENERATE_PLURALS_TS_FILE
)

find_program(ZTERMY_PWSH_EXECUTABLE NAMES pwsh REQUIRED)
add_custom_target(ztermy_translation_gate
    COMMAND
        "${ZTERMY_PWSH_EXECUTABLE}" -NoProfile -File
        "${CMAKE_CURRENT_SOURCE_DIR}/scripts/verify_translations.ps1"
        -CatalogPath "${ZTERMY_TRANSLATION_FILES}"
        -SourceRoot "${CMAKE_CURRENT_SOURCE_DIR}"
    DEPENDS update_translations
    COMMENT "Verifying translation freshness, completeness, placeholders, and localization call sites"
    VERBATIM
)

add_custom_target(ztermy_code_structure_gate
    COMMAND pwsh -NoProfile -ExecutionPolicy Bypass
            -File "${CMAKE_CURRENT_SOURCE_DIR}/scripts/code_health_report.ps1"
            -RootPath "${CMAKE_CURRENT_SOURCE_DIR}"
            -Check
    COMMENT "Checking source-size budgets and dependency direction"
    VERBATIM
)

add_custom_target(ztermy_code_health_report
    COMMAND pwsh -NoProfile -ExecutionPolicy Bypass
            -File "${CMAKE_CURRENT_SOURCE_DIR}/scripts/code_health_report.ps1"
            -RootPath "${CMAKE_CURRENT_SOURCE_DIR}"
            -OutputPath "docs/reports/CODE_HEALTH_BASELINE.md"
    COMMENT "Generating the Ztermy code-health report"
    VERBATIM
)
if(BUILD_TESTING)
    add_test(
        NAME translation-catalog
        COMMAND
            "${ZTERMY_PWSH_EXECUTABLE}" -NoProfile -File
            "${CMAKE_CURRENT_SOURCE_DIR}/scripts/verify_translations.ps1"
            -CatalogPath "${ZTERMY_TRANSLATION_FILES}"
            -SourceRoot "${CMAKE_CURRENT_SOURCE_DIR}"
    )
    set_tests_properties(translation-catalog PROPERTIES
        ENVIRONMENT "ZTERMY_LUPDATE=$<TARGET_FILE:Qt6::lupdate>"
    )
endif()

qt_generate_foreign_qml_types(ztermy_terminal_ui ztermy)

target_compile_features(ztermy PRIVATE cxx_std_23)
target_include_directories(ztermy PRIVATE
    "${CMAKE_CURRENT_BINARY_DIR}"
    "${ZTERMY_GENERATED_DIRECTORY}"
    src
    src/ui/terminal
    src/ui
)

target_compile_definitions(ztermy PRIVATE
    NOMINMAX
    UNICODE
    WIN32_LEAN_AND_MEAN
    _UNICODE
    $<$<CONFIG:Debug>:ZTERMY_DEBUG_BUILD=1>
)

if(ZTERMY_STATIC_BUILD)
    target_compile_definitions(ztermy PRIVATE ZTERMY_STATIC_BUILD=1)
endif()

target_link_libraries(ztermy PRIVATE
    ztermy_terminal_image_codec
    ztermy_application_controller
    ztermy_ai_application
    ztermy_ai_context
    ztermy_ai_permission_store
    ztermy_ai_quick_message_store
    ztermy_ai_user_skill_catalog
    ztermy_application_actions
    ztermy_application_diagnostics
    ztermy_credential_vault
    ztermy_core_config
    ztermy_core_windowing
    ztermy_forwarding_persistence
    ztermy_forwarding_session
    ztermy_ssh_persistence
    ztermy_ssh_session
    ztermy_sftp_session
    ztermy_session_logging
    ztermy_terminal_session
    ztermy_terminal_transport
    ztermy_terminal_ui
    ztermy_windows_clipboard
    ztermy_icon_rendering
    ztermy_workbench_persistence
    Qt6::Core
    Qt6::Gui
    Qt6::Quick
    Qt6::QuickControls2
    Qt6::Svg
    dbghelp
    dwmapi
    shell32
    propsys
    ole32
)

add_custom_target(ztermy_window_runtime_smoke
    COMMAND "${CMAKE_COMMAND}" -E rm -rf
            "${CMAKE_CURRENT_BINARY_DIR}/test-data/window-runtime-smoke"
    COMMAND "$<TARGET_FILE:ztermy>"
            --window-runtime-smoke
            --data-dir "${CMAKE_CURRENT_BINARY_DIR}/test-data/window-runtime-smoke"
    DEPENDS ztermy
    COMMENT "Checking the real window keeps its maximized state across minimize, present and restore"
    USES_TERMINAL
    VERBATIM
)

add_custom_target(ztermy_window_appearance_runtime_smoke
    COMMAND "${CMAKE_COMMAND}" -E rm -rf
            "${CMAKE_CURRENT_BINARY_DIR}/test-data/window-appearance-smoke"
    COMMAND "$<TARGET_FILE:ztermy>"
            --window-appearance-smoke
            --data-dir "${CMAKE_CURRENT_BINARY_DIR}/test-data/window-appearance-smoke"
    DEPENDS ztermy
    COMMENT "Checking Windows DWM theme, opacity, and backdrop state"
    USES_TERMINAL
    VERBATIM
)

add_custom_target(ztermy_window_resize_runtime_smoke
    COMMAND "${CMAKE_COMMAND}" -E rm -rf
            "${CMAKE_CURRENT_BINARY_DIR}/test-data/window-resize-smoke"
    COMMAND "$<TARGET_FILE:ztermy>"
            --window-resize-smoke
            --data-dir "${CMAKE_CURRENT_BINARY_DIR}/test-data/window-resize-smoke"
    DEPENDS ztermy
    COMMENT "Checking native resize hit areas and system cursors"
    USES_TERMINAL
    VERBATIM
)

add_custom_target(ztermy_window_dpi_runtime_smoke
    COMMAND "${CMAKE_COMMAND}" -E rm -rf
            "${CMAKE_CURRENT_BINARY_DIR}/test-data/window-dpi-smoke"
    COMMAND "${CMAKE_COMMAND}"
            "-DZTERMY_DPI_SMOKE_EXECUTABLE=$<TARGET_FILE:ztermy>"
            "-DZTERMY_DPI_SMOKE_DATA_ROOT=${CMAKE_CURRENT_BINARY_DIR}/test-data/window-dpi-smoke"
            -P "${CMAKE_CURRENT_SOURCE_DIR}/cmake/RunWindowDpiSmoke.cmake"
    DEPENDS ztermy
    COMMENT "Checking logical geometry, physical pixels, and native caption hit testing at 100%-200% scale"
    USES_TERMINAL
    VERBATIM
)

add_custom_target(ztermy_ui_layout_runtime_smoke
    COMMAND "${CMAKE_COMMAND}" -E rm -rf
            "${CMAKE_CURRENT_BINARY_DIR}/test-data/ui-layout-smoke"
    COMMAND "$<TARGET_FILE:ztermy>"
            --ui-layout-smoke
            --data-dir "${CMAKE_CURRENT_BINARY_DIR}/test-data/ui-layout-smoke"
    DEPENDS ztermy
    COMMENT "Checking compact and regular QML layout breakpoints in the real window"
    USES_TERMINAL
    VERBATIM
)

add_custom_target(ztermy_ui_keyboard_runtime_smoke
    COMMAND "${CMAKE_COMMAND}" -E rm -rf
            "${CMAKE_CURRENT_BINARY_DIR}/test-data/ui-keyboard-smoke"
    COMMAND "$<TARGET_FILE:ztermy>"
            --ui-keyboard-smoke
            --data-dir "${CMAKE_CURRENT_BINARY_DIR}/test-data/ui-keyboard-smoke"
    DEPENDS ztermy
    COMMENT "Checking the real-window keyboard route and shared control behavior"
    USES_TERMINAL
    VERBATIM
)

add_custom_target(ztermy_title_navigation_mouse_smoke
    COMMAND "$<TARGET_FILE:ztermy>"
            --title-navigation-mouse-smoke
            --data-dir "${CMAKE_CURRENT_BINARY_DIR}/test-data/title-navigation-mouse"
    DEPENDS ztermy
    COMMENT "Checking mouse navigation with no terminal tabs"
    USES_TERMINAL
    VERBATIM
)

add_custom_target(ztermy_terminal_render_runtime_smoke
    COMMAND "${CMAKE_COMMAND}" -E rm -rf
            "${CMAKE_CURRENT_BINARY_DIR}/test-data/terminal-render-smoke"
    COMMAND "$<TARGET_FILE:ztermy>"
            --terminal-render-smoke
            --data-dir "${CMAKE_CURRENT_BINARY_DIR}/test-data/terminal-render-smoke"
    DEPENDS ztermy
    COMMENT "Checking terminal rendering and GUI responsiveness under large output"
    USES_TERMINAL
    VERBATIM
)

add_executable(ztermy_performance_launcher WIN32
    tools/PerformanceBenchmarkLauncher.cpp
)
target_compile_features(ztermy_performance_launcher PRIVATE cxx_std_23)
target_compile_definitions(ztermy_performance_launcher PRIVATE
    NOMINMAX
    UNICODE
    WIN32_LEAN_AND_MEAN
    _UNICODE
)
if(MSVC)
    target_compile_options(ztermy_performance_launcher PRIVATE
        /permissive-
        /utf-8
        /W4
        /Zc:__cplusplus
    )
endif()

add_executable(ztermy_performance_report
    tools/PerformanceReport.cpp
)
target_compile_features(ztermy_performance_report PRIVATE cxx_std_23)
target_link_libraries(ztermy_performance_report PRIVATE
    ztermy_application_diagnostics
    Qt6::Core
)
if(MSVC)
    target_compile_options(ztermy_performance_report PRIVATE
        /permissive-
        /utf-8
        /W4
        /Zc:__cplusplus
    )
endif()

add_custom_target(ztermy_performance_baseline
    COMMAND "${CMAKE_COMMAND}" -E env
            "QSG_INFO=1"
            "QT_DISABLE_SHADER_DISK_CACHE=1"
            "$<TARGET_FILE:ztermy_performance_launcher>"
    DEPENDS
        ztermy
        ztermy_performance_launcher
    COMMENT "Capturing reproducible terminal render performance evidence"
    USES_TERMINAL
    VERBATIM
)

add_custom_target(ztermy_terminal_row_reuse_diagnostic
    COMMAND "${CMAKE_COMMAND}" -E env
            "ZTERMY_PERFORMANCE_ROW_REUSE_DIAGNOSTIC=1"
            "QSG_INFO=1"
            "QT_DISABLE_SHADER_DISK_CACHE=1"
            "$<TARGET_FILE:ztermy_performance_launcher>"
    DEPENDS
        ztermy
        ztermy_performance_launcher
    COMMENT "Measuring the snapshot-only upper bound for terminal row reuse"
    USES_TERMINAL
    VERBATIM
)

add_custom_target(ztermy_terminal_paint_phase_diagnostic
    COMMAND "${CMAKE_COMMAND}" -E env
            "ZTERMY_PERFORMANCE_PAINT_PHASE_DIAGNOSTIC=1"
            "QSG_INFO=1"
            "QT_DISABLE_SHADER_DISK_CACHE=1"
            "$<TARGET_FILE:ztermy_performance_launcher>"
    DEPENDS
        ztermy
        ztermy_performance_launcher
    COMMENT "Measuring terminal CPU paint phases under large output"
    USES_TERMINAL
    VERBATIM
)

add_custom_target(ztermy_ui_performance_baseline
    COMMAND "${CMAKE_COMMAND}" -E env
            "QSG_INFO=1"
            "QSG_RENDER_TIMING=1"
            "QT_DISABLE_SHADER_DISK_CACHE=1"
            "$<TARGET_FILE:ztermy_performance_launcher>" --ui
    DEPENDS
        ztermy
        ztermy_performance_launcher
    COMMENT "Capturing reproducible QML and AI interaction performance evidence"
    USES_TERMINAL
    VERBATIM
)

add_custom_target(ztermy_composition_performance_matrix
    COMMAND "${CMAKE_COMMAND}"
            "-DLAUNCHER=$<TARGET_FILE:ztermy_performance_launcher>"
            "-DOUTPUT_ROOT=${CMAKE_CURRENT_BINARY_DIR}/test-data"
            "-DRUN_COUNT=5"
            -P "${CMAKE_CURRENT_SOURCE_DIR}/cmake/RunPerformanceCompositionMatrix.cmake"
    DEPENDS
        ztermy
        ztermy_performance_launcher
    COMMENT "Comparing Acrylic, Mica, transparent, and opaque composition with identical workloads"
    USES_TERMINAL
    VERBATIM
)

add_custom_target(ztermy_warp_performance_diagnostic
    COMMAND "${CMAKE_COMMAND}" -E env
            "ZTERMY_PERFORMANCE_BACKDROP=opaque"
            "QSG_INFO=1"
            "QSG_RHI_PREFER_SOFTWARE_RENDERER=1"
            "QT_DISABLE_SHADER_DISK_CACHE=1"
            "$<TARGET_FILE:ztermy_performance_launcher>"
    COMMAND "${CMAKE_COMMAND}" -E env
            "ZTERMY_PERFORMANCE_BACKDROP=opaque"
            "QSG_INFO=1"
            "QSG_RENDER_TIMING=1"
            "QSG_RHI_PREFER_SOFTWARE_RENDERER=1"
            "QT_DISABLE_SHADER_DISK_CACHE=1"
            "$<TARGET_FILE:ztermy_performance_launcher>" --ui
    DEPENDS
        ztermy
        ztermy_performance_launcher
    COMMENT "Checking the terminal and UI benchmarks on explicitly requested D3D11 WARP"
    USES_TERMINAL
    VERBATIM
)

add_custom_target(ztermy_lifecycle_runtime_smoke
    COMMAND "${CMAKE_COMMAND}" -E rm -rf
            "${CMAKE_CURRENT_BINARY_DIR}/test-data/lifecycle-runtime-smoke"
    COMMAND "$<TARGET_FILE:ztermy>"
            --lifecycle-runtime-smoke
            --data-dir "${CMAKE_CURRENT_BINARY_DIR}/test-data/lifecycle-runtime-smoke"
    DEPENDS ztermy
    COMMENT "Checking repeated ConPTY tab startup, close, and orderly multi-session shutdown"
    USES_TERMINAL
    VERBATIM
)

add_custom_target(ztermy_real_host_ui_runtime_smoke
    COMMAND "${CMAKE_COMMAND}" -E rm -rf
            "${CMAKE_CURRENT_BINARY_DIR}/test-data/real-host-ui-smoke"
    COMMAND "$<TARGET_FILE:ztermy>"
            --real-host-ui-smoke
            --data-dir "${CMAKE_CURRENT_BINARY_DIR}/test-data/real-host-ui-smoke"
    DEPENDS ztermy
    COMMENT "Checking the integrated SSH and SFTP UI against an explicitly configured real host"
    USES_TERMINAL
    VERBATIM
)

if(ZTERMY_STATIC_BUILD)
    install(TARGETS ztermy RUNTIME DESTINATION . COMPONENT Runtime)
else()
    install(TARGETS ztermy RUNTIME DESTINATION . COMPONENT Runtime)
    install(
        FILES ${RUNTIME_DEPENDENCIES}
        DESTINATION .
        COMPONENT Runtime
    )

    set(ZTERMY_DYNAMIC_DEPLOY_ROOT
        "${CMAKE_CURRENT_BINARY_DIR}/package/dynamic"
    )
    qt_generate_deploy_qml_app_script(
        TARGET ztermy
        OUTPUT_SCRIPT ZTERMY_DYNAMIC_DEPLOY_SCRIPT
        NO_COMPILER_RUNTIME
        NO_TRANSLATIONS
    )
    install(
        SCRIPT "${ZTERMY_DYNAMIC_DEPLOY_SCRIPT}"
        COMPONENT Runtime
    )
    install(CODE [[
        set(ztermy_deploy_bin "${CMAKE_INSTALL_PREFIX}/bin")
        if(EXISTS "${ztermy_deploy_bin}")
            file(GLOB ztermy_deploy_bin_files
                LIST_DIRECTORIES FALSE
                "${ztermy_deploy_bin}/*"
            )
            foreach(ztermy_deploy_file IN LISTS ztermy_deploy_bin_files)
                cmake_path(GET ztermy_deploy_file FILENAME ztermy_deploy_name)
                file(RENAME
                    "${ztermy_deploy_file}"
                    "${CMAKE_INSTALL_PREFIX}/${ztermy_deploy_name}"
                )
            endforeach()
            file(REMOVE_RECURSE "${ztermy_deploy_bin}")
        endif()
        file(WRITE "${CMAKE_INSTALL_PREFIX}/qt.conf"
            "[Paths]\nPrefix = .\nPlugins = plugins\nQml2Imports = qml\n"
        )
    ]] COMPONENT Runtime)

    add_custom_target(ztermy_dynamic_deploy
        COMMAND "${CMAKE_COMMAND}" -E rm -rf "${ZTERMY_DYNAMIC_DEPLOY_ROOT}"
        COMMAND "${CMAKE_COMMAND}"
                --install "${CMAKE_CURRENT_BINARY_DIR}"
                --prefix "${ZTERMY_DYNAMIC_DEPLOY_ROOT}"
                --component Runtime
        DEPENDS ztermy
        COMMENT "Creating an isolated dynamic Qt developer deployment"
        VERBATIM
    )

    add_custom_target(ztermy_dynamic_deploy_smoke
        COMMAND "${CMAKE_COMMAND}"
                "-DZTERMY_DEPLOYED_EXECUTABLE=${ZTERMY_DYNAMIC_DEPLOY_ROOT}/ztermy.exe"
                "-DZTERMY_DEPLOYED_DATA_DIR=${ZTERMY_DYNAMIC_DEPLOY_ROOT}/smoke-data"
                -P "${CMAKE_CURRENT_SOURCE_DIR}/cmake/RunDynamicDeploymentSmoke.cmake"
        DEPENDS ztermy_dynamic_deploy
        COMMENT "Starting ztermy from the isolated dynamic Qt deployment"
        VERBATIM
    )
endif()

if(ZTERMY_STATIC_BUILD)
    set(ZTERMY_PORTABLE_PACKAGE_ROOT "${CMAKE_CURRENT_BINARY_DIR}/package/portable")
    file(MAKE_DIRECTORY "${ZTERMY_PORTABLE_PACKAGE_ROOT}")
    add_custom_target(ztermy_portable_package
        COMMAND "${CMAKE_COMMAND}" -E rm -rf "ztermy-${PROJECT_VERSION}-windows-x64-static"
        COMMAND "${CMAKE_COMMAND}" -E make_directory "ztermy-${PROJECT_VERSION}-windows-x64-static"
        COMMAND "${CMAKE_COMMAND}" -E copy "$<TARGET_FILE:ztermy>"
                "ztermy-${PROJECT_VERSION}-windows-x64-static/ztermy.exe"
        COMMAND "${CMAKE_COMMAND}" -E touch
                "ztermy-${PROJECT_VERSION}-windows-x64-static/portable.flag"
        COMMAND "${CMAKE_COMMAND}" -E tar cf
                "ztermy-${PROJECT_VERSION}-windows-x64-static-portable.zip"
                --format=zip
                "ztermy-${PROJECT_VERSION}-windows-x64-static"
        WORKING_DIRECTORY "${ZTERMY_PORTABLE_PACKAGE_ROOT}"
        DEPENDS ztermy
        COMMENT "Creating the self-contained ztermy portable package"
        VERBATIM
    )
else()
    set(ZTERMY_PORTABLE_PACKAGE_ROOT "${CMAKE_CURRENT_BINARY_DIR}/package/portable")
    file(MAKE_DIRECTORY "${ZTERMY_PORTABLE_PACKAGE_ROOT}")
    add_custom_target(ztermy_portable_package
        COMMAND "${CMAKE_COMMAND}"
                "-DZTERMY_DYNAMIC_DEPLOY_ROOT=${ZTERMY_DYNAMIC_DEPLOY_ROOT}"
                "-DZTERMY_PORTABLE_PACKAGE_ROOT=${ZTERMY_PORTABLE_PACKAGE_ROOT}"
                "-DZTERMY_PORTABLE_VERSION=${PROJECT_VERSION}"
                -P "${CMAKE_CURRENT_SOURCE_DIR}/cmake/PackageDynamicPortable.cmake"
        DEPENDS ztermy_dynamic_deploy_smoke
        COMMENT "Creating the deployed dynamic Qt ztermy portable package"
        VERBATIM
    )
    add_custom_target(ztermy_portable_contract_smoke
        COMMAND "${CMAKE_COMMAND}"
                "-DZTERMY_PORTABLE_ARCHIVE=${ZTERMY_PORTABLE_PACKAGE_ROOT}/ztermy-${PROJECT_VERSION}-windows-x64-dynamic-portable.zip"
                "-DZTERMY_PORTABLE_INSPECTION_ROOT=${CMAKE_CURRENT_BINARY_DIR}/test-data/dynamic-portable-contract"
                "-DZTERMY_PORTABLE_VERSION=${PROJECT_VERSION}"
                -P "${CMAKE_CURRENT_SOURCE_DIR}/cmake/VerifyDynamicPortable.cmake"
        DEPENDS ztermy_portable_package
        COMMENT "Inspecting and starting the dynamic portable archive"
        VERBATIM
    )
endif()

if(MSVC)
    target_compile_options(ztermy_windows_icon_generator PRIVATE
        /permissive-
        /utf-8
        /W4
        /Zc:__cplusplus
    )

    target_compile_options(ztermy_core_diagnostics PRIVATE
        /permissive-
        /utf-8
        /W4
        /Zc:__cplusplus
    )

    target_compile_options(ztermy_application_diagnostics PRIVATE
        /permissive-
        /utf-8
        /W4
        /Zc:__cplusplus
    )

    target_compile_options(ztermy_core_config PRIVATE
        /permissive-
        /utf-8
        /W4
        /Zc:__cplusplus
    )

    target_compile_options(ztermy_core_windowing PRIVATE
        /permissive-
        /utf-8
        /W4
        /Zc:__cplusplus
    )

    target_compile_options(ztermy_credential_vault PRIVATE
        /permissive-
        /utf-8
        /W4
        /Zc:__cplusplus
    )

    target_compile_options(ztermy_terminal_transport PRIVATE
        /permissive-
        /utf-8
        /W4
        /Zc:__cplusplus
    )

    target_compile_options(ztermy_terminal_engine PRIVATE
        /permissive-
        /utf-8
        /W4
        /Zc:__cplusplus
    )

    target_compile_options(ztermy_session_logging PRIVATE
        /permissive-
        /utf-8
        /W4
        /Zc:__cplusplus
    )

    target_compile_options(ztermy_ssh_transport PRIVATE
        /permissive-
        /utf-8
        /W4
        /Zc:__cplusplus
    )

    target_compile_options(ztermy_ssh_domain PRIVATE
        /permissive-
        /utf-8
        /W4
        /Zc:__cplusplus
    )

    target_compile_options(ztermy_remote_telemetry PRIVATE
        /permissive-
        /utf-8
        /W4
        /Zc:__cplusplus
    )

    target_compile_options(ztermy_ssh_persistence PRIVATE
        /permissive-
        /utf-8
        /W4
        /Zc:__cplusplus
    )

    target_compile_options(ztermy_terminal_session PRIVATE
        /permissive-
        /utf-8
        /W4
        /Zc:__cplusplus
    )

    target_compile_options(ztermy_ssh_session PRIVATE
        /permissive-
        /utf-8
        /W4
        /Zc:__cplusplus
    )

    target_compile_options(ztermy_terminal_ui PRIVATE
        /permissive-
        /utf-8
        /W4
        /Zc:__cplusplus
    )

    target_compile_options(ztermy PRIVATE
        /permissive-
        /utf-8
        /W4
        /Zc:__cplusplus
        # Qt's generated QML cache instantiates unreachable fallback branches in Qt headers.
        /wd4702
    )
endif()

if(BUILD_TESTING)
    find_package(Qt6 6.8 REQUIRED COMPONENTS Network Test)

    qt_add_executable(ztermy_terminal_text_codec_tests
        tests/terminal_text_codec_tests.cpp
    )
    target_compile_features(ztermy_terminal_text_codec_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_terminal_text_codec_tests PRIVATE
        ztermy_ssh_session
        Qt6::Test
    )
    if(MSVC)
        target_compile_options(ztermy_terminal_text_codec_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()
    add_test(NAME terminal-text-codec COMMAND ztermy_terminal_text_codec_tests)

    qt_add_executable(ztermy_remote_telemetry_tests
        tests/remote_telemetry_tests.cpp
    )
    target_compile_features(ztermy_remote_telemetry_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_remote_telemetry_tests PRIVATE
        ztermy_remote_telemetry
        Qt6::Test
    )
    if(MSVC)
        target_compile_options(ztermy_remote_telemetry_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()
    add_test(NAME remote-telemetry COMMAND ztermy_remote_telemetry_tests)

    qt_add_executable(ztermy_diagnostic_reporter_tests
        tests/diagnostic_reporter_tests.cpp
    )
    target_compile_features(ztermy_diagnostic_reporter_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_diagnostic_reporter_tests PRIVATE
        ztermy_application_diagnostics
        Qt6::Test
    )
    if(MSVC)
        target_compile_options(ztermy_diagnostic_reporter_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()
    add_test(NAME diagnostic-reporter COMMAND ztermy_diagnostic_reporter_tests)

    qt_add_executable(ztermy_performance_evidence_tests
        tests/performance_evidence_tests.cpp
    )
    target_compile_features(ztermy_performance_evidence_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_performance_evidence_tests PRIVATE
        ztermy_application_diagnostics
        Qt6::Test
    )
    if(MSVC)
        target_compile_options(ztermy_performance_evidence_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()
    add_test(NAME performance-evidence COMMAND ztermy_performance_evidence_tests)

    qt_add_executable(ztermy_application_paths_tests
        tests/application_paths_tests.cpp
    )

    target_compile_features(ztermy_application_paths_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_application_paths_tests PRIVATE
        ztermy_core_config
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_application_paths_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME application-paths COMMAND ztermy_application_paths_tests)

    qt_add_executable(ztermy_session_log_writer_tests
        tests/session_log_writer_tests.cpp
    )

    target_compile_features(ztermy_session_log_writer_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_session_log_writer_tests PRIVATE
        ztermy_session_logging
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_session_log_writer_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME session-log-writer COMMAND ztermy_session_log_writer_tests)

    qt_add_executable(ztermy_application_settings_tests
        tests/application_settings_tests.cpp
    )

    target_compile_features(ztermy_application_settings_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_application_settings_tests PRIVATE
        ztermy_core_config
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_application_settings_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME application-settings COMMAND ztermy_application_settings_tests)

    qt_add_executable(ztermy_terminal_theme_catalog_tests
        tests/terminal_theme_catalog_tests.cpp
    )

    target_compile_features(ztermy_terminal_theme_catalog_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_terminal_theme_catalog_tests PRIVATE
        ztermy_core_config
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_terminal_theme_catalog_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME terminal-theme-catalog COMMAND ztermy_terminal_theme_catalog_tests)

    qt_add_executable(ztermy_last_known_good_file_tests
        tests/last_known_good_file_tests.cpp
    )

    target_compile_features(ztermy_last_known_good_file_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_last_known_good_file_tests PRIVATE
        ztermy_core_persistence
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_last_known_good_file_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME last-known-good-file COMMAND ztermy_last_known_good_file_tests)

    qt_add_executable(ztermy_action_registry_tests
        tests/action_registry_tests.cpp
    )

    target_compile_features(ztermy_action_registry_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_action_registry_tests PRIVATE
        ztermy_application_actions
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_action_registry_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME action-registry COMMAND ztermy_action_registry_tests)

    qt_add_executable(ztermy_sftp_types_tests
        tests/sftp_types_tests.cpp
    )

    target_compile_features(ztermy_sftp_types_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_sftp_types_tests PRIVATE
        ztermy_sftp_domain
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_sftp_types_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME sftp-types COMMAND ztermy_sftp_types_tests)

    qt_add_executable(ztermy_port_forwarding_rule_store_tests
        tests/port_forwarding_rule_store_tests.cpp
    )

    target_compile_features(ztermy_port_forwarding_rule_store_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_port_forwarding_rule_store_tests PRIVATE
        ztermy_forwarding_persistence
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_port_forwarding_rule_store_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME port-forwarding-rule-store COMMAND ztermy_port_forwarding_rule_store_tests)

    qt_add_executable(ztermy_socks5_protocol_tests
        tests/socks5_protocol_tests.cpp
    )

    target_compile_features(ztermy_socks5_protocol_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_socks5_protocol_tests PRIVATE
        ztermy_forwarding_domain
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_socks5_protocol_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME socks5-protocol COMMAND ztermy_socks5_protocol_tests)

    qt_add_executable(ztermy_port_forwarding_job_tests
        tests/port_forwarding_job_tests.cpp
    )

    target_compile_features(ztermy_port_forwarding_job_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_port_forwarding_job_tests PRIVATE
        ztermy_forwarding_session
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_port_forwarding_job_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME port-forwarding-job COMMAND ztermy_port_forwarding_job_tests)

    qt_add_executable(ztermy_port_forwarding_real_host_tests
        tests/port_forwarding_real_host_tests.cpp
    )

    target_compile_features(ztermy_port_forwarding_real_host_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_port_forwarding_real_host_tests PRIVATE
        ztermy_forwarding_session
        Qt6::Network
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_port_forwarding_real_host_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME port-forwarding-real-host COMMAND ztermy_port_forwarding_real_host_tests)

    qt_add_executable(ztermy_transfer_queue_tests
        tests/transfer_queue_tests.cpp
    )

    target_compile_features(ztermy_transfer_queue_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_transfer_queue_tests PRIVATE
        ztermy_sftp_domain
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_transfer_queue_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME transfer-queue COMMAND ztermy_transfer_queue_tests)

    qt_add_executable(ztermy_transfer_batch_tests
        tests/transfer_batch_tests.cpp
    )

    target_compile_features(ztermy_transfer_batch_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_transfer_batch_tests PRIVATE
        ztermy_sftp_domain
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_transfer_batch_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME transfer-batch COMMAND ztermy_transfer_batch_tests)

    qt_add_executable(ztermy_transfer_planner_tests
        tests/transfer_planner_tests.cpp
    )

    target_compile_features(ztermy_transfer_planner_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_transfer_planner_tests PRIVATE
        ztermy_sftp_domain
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_transfer_planner_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME transfer-planner COMMAND ztermy_transfer_planner_tests)

    qt_add_executable(ztermy_transfer_source_adapters_tests
        tests/transfer_source_adapters_tests.cpp
    )

    target_compile_features(ztermy_transfer_source_adapters_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_transfer_source_adapters_tests PRIVATE
        ztermy_sftp_session
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_transfer_source_adapters_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME transfer-source-adapters COMMAND ztermy_transfer_source_adapters_tests)

    qt_add_executable(ztermy_transfer_batch_materializer_tests
        tests/transfer_batch_materializer_tests.cpp
    )

    target_compile_features(ztermy_transfer_batch_materializer_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_transfer_batch_materializer_tests PRIVATE
        ztermy_sftp_session
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_transfer_batch_materializer_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME transfer-batch-materializer COMMAND ztermy_transfer_batch_materializer_tests)

    qt_add_executable(ztermy_transfer_batch_coordinator_tests
        tests/transfer_batch_coordinator_tests.cpp
    )

    target_compile_features(ztermy_transfer_batch_coordinator_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_transfer_batch_coordinator_tests PRIVATE
        ztermy_sftp_session
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_transfer_batch_coordinator_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME transfer-batch-coordinator COMMAND ztermy_transfer_batch_coordinator_tests)

    qt_add_executable(ztermy_sftp_session_tests
        tests/sftp_session_tests.cpp
    )

    target_compile_features(ztermy_sftp_session_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_sftp_session_tests PRIVATE
        ztermy_application_controller
        ztermy_sftp_session
        Qt6::Network
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_sftp_session_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME sftp-session COMMAND ztermy_sftp_session_tests)

    qt_add_executable(ztermy_sftp_filename_codec_tests
        tests/sftp_filename_codec_tests.cpp
    )
    target_compile_features(ztermy_sftp_filename_codec_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_sftp_filename_codec_tests PRIVATE ztermy_sftp_session Qt6::Test)
    if(MSVC)
        target_compile_options(ztermy_sftp_filename_codec_tests PRIVATE /permissive- /utf-8 /W4 /Zc:__cplusplus)
    endif()
    add_test(NAME sftp-filename-codec COMMAND ztermy_sftp_filename_codec_tests)

    qt_add_executable(ztermy_sftp_directory_model_tests
        tests/sftp_directory_model_tests.cpp
    )

    target_compile_features(ztermy_sftp_directory_model_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_sftp_directory_model_tests PRIVATE
        ztermy_sftp_session
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_sftp_directory_model_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME sftp-directory-model COMMAND ztermy_sftp_directory_model_tests)

    qt_add_executable(ztermy_transfer_executor_tests
        tests/transfer_executor_tests.cpp
    )

    target_compile_features(ztermy_transfer_executor_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_transfer_executor_tests PRIVATE
        ztermy_sftp_session
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_transfer_executor_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME transfer-executor COMMAND ztermy_transfer_executor_tests)

    qt_add_executable(ztermy_transfer_manager_tests
        tests/transfer_manager_tests.cpp
    )

    target_compile_features(ztermy_transfer_manager_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_transfer_manager_tests PRIVATE
        ztermy_sftp_session
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_transfer_manager_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME transfer-manager COMMAND ztermy_transfer_manager_tests)

    qt_add_executable(ztermy_transfer_recovery_store_tests
        tests/transfer_recovery_store_tests.cpp
    )

    target_compile_features(ztermy_transfer_recovery_store_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_transfer_recovery_store_tests PRIVATE
        ztermy_sftp_session
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_transfer_recovery_store_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME transfer-recovery-store COMMAND ztermy_transfer_recovery_store_tests)

    qt_add_executable(ztermy_transfer_batch_recovery_store_tests
        tests/transfer_batch_recovery_store_tests.cpp
    )

    target_compile_features(ztermy_transfer_batch_recovery_store_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_transfer_batch_recovery_store_tests PRIVATE
        ztermy_sftp_session
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_transfer_batch_recovery_store_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME transfer-batch-recovery-store COMMAND ztermy_transfer_batch_recovery_store_tests)

    qt_add_executable(ztermy_quick_command_store_tests
        tests/quick_command_store_tests.cpp
    )

    target_compile_features(ztermy_quick_command_store_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_quick_command_store_tests PRIVATE
        ztermy_workbench_persistence
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_quick_command_store_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME quick-command-store COMMAND ztermy_quick_command_store_tests)

    qt_add_executable(ztermy_script_definition_tests
        tests/script_definition_tests.cpp
    )

    target_compile_features(ztermy_script_definition_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_script_definition_tests PRIVATE
        ztermy_workbench_domain
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_script_definition_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /WX
        )
    endif()

    add_test(NAME script-definition COMMAND ztermy_script_definition_tests)

    qt_add_executable(ztermy_script_store_tests
        tests/script_store_tests.cpp
    )

    target_compile_features(ztermy_script_store_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_script_store_tests PRIVATE
        ztermy_workbench_persistence
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_script_store_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /WX
        )
    endif()

    add_test(NAME script-store COMMAND ztermy_script_store_tests)


    qt_add_executable(ztermy_script_execution_tests
        tests/script_execution_tests.cpp
    )

    target_compile_features(ztermy_script_execution_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_script_execution_tests PRIVATE
        ztermy_workbench_domain
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_script_execution_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /WX
        )
    endif()

    add_test(NAME script-execution COMMAND ztermy_script_execution_tests)

    qt_add_executable(ztermy_workspace_state_store_tests
        tests/workspace_state_store_tests.cpp
    )

    target_compile_features(ztermy_workspace_state_store_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_workspace_state_store_tests PRIVATE
        ztermy_workbench_persistence
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_workspace_state_store_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME workspace-state-store COMMAND ztermy_workspace_state_store_tests)

    qt_add_executable(ztermy_workbench_domain_tests
        tests/workbench_domain_tests.cpp
    )

    target_compile_features(ztermy_workbench_domain_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_workbench_domain_tests PRIVATE
        ztermy_workbench_domain
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_workbench_domain_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME workbench-domain COMMAND ztermy_workbench_domain_tests)

    qt_add_executable(ztermy_localization_manager_tests
        tests/localization_manager_tests.cpp
        src/application/LocalizationManager.cpp
        src/application/LocalizationManager.h
    )

    target_compile_features(ztermy_localization_manager_tests PRIVATE cxx_std_23)
    target_include_directories(ztermy_localization_manager_tests PRIVATE src)
    target_link_libraries(ztermy_localization_manager_tests PRIVATE
        ztermy_core_config
        Qt6::Qml
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_localization_manager_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME localization-manager COMMAND ztermy_localization_manager_tests)

    qt_add_executable(ztermy_font_catalog_tests
        tests/font_catalog_tests.cpp
        src/application/FontCatalog.cpp
        src/application/FontCatalog.h
    )

    target_compile_features(ztermy_font_catalog_tests PRIVATE cxx_std_23)
    target_include_directories(ztermy_font_catalog_tests PRIVATE src)
    target_link_libraries(ztermy_font_catalog_tests PRIVATE
        Qt6::Gui
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_font_catalog_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME font-catalog COMMAND ztermy_font_catalog_tests)

    qt_add_executable(ztermy_application_info_tests
        tests/application_info_tests.cpp
        src/ui/ApplicationInfo.cpp
        src/ui/ApplicationInfo.h
    )
    target_compile_features(ztermy_application_info_tests PRIVATE cxx_std_23)
    target_include_directories(ztermy_application_info_tests PRIVATE src "${ZTERMY_GENERATED_DIRECTORY}")
    target_link_libraries(ztermy_application_info_tests PRIVATE Qt6::Gui Qt6::Qml Qt6::Test)
    if(MSVC)
        target_compile_options(ztermy_application_info_tests PRIVATE /permissive- /utf-8 /W4)
    endif()
    add_test(NAME application-info COMMAND ztermy_application_info_tests)
    qt_add_executable(ztermy_terminal_tab_list_model_tests
        tests/terminal_tab_list_model_tests.cpp
        src/ui/TerminalTabListModel.cpp
        src/ui/TerminalTabListModel.h
    )
    target_compile_features(ztermy_terminal_tab_list_model_tests PRIVATE cxx_std_23)
    target_include_directories(ztermy_terminal_tab_list_model_tests PRIVATE src)
    target_link_libraries(ztermy_terminal_tab_list_model_tests PRIVATE Qt6::Qml Qt6::Test)
    if(MSVC)
        target_compile_options(ztermy_terminal_tab_list_model_tests PRIVATE /permissive- /utf-8 /W4)
    endif()
    add_test(NAME terminal-tab-list-model COMMAND ztermy_terminal_tab_list_model_tests)

    qt_add_executable(ztermy_credential_vault_tests
        tests/credential_vault_tests.cpp
    )

    target_compile_features(ztermy_credential_vault_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_credential_vault_tests PRIVATE
        ztermy_credential_vault
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_credential_vault_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME credential-vault COMMAND ztermy_credential_vault_tests)

    qt_add_executable(ztermy_latency_histogram_tests
        tests/latency_histogram_tests.cpp
    )

    target_compile_features(ztermy_latency_histogram_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_latency_histogram_tests PRIVATE
        ztermy_core_diagnostics
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_latency_histogram_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME latency-histogram COMMAND ztermy_latency_histogram_tests)

    qt_add_executable(ztermy_window_hit_test_tests
        tests/window_hit_test_tests.cpp
        src/platform/windows/WindowHitTest.cpp
        src/platform/windows/WindowHitTest.h
        src/platform/windows/WindowsUiSettings.cpp
        src/platform/windows/WindowsUiSettings.h
    )

    target_compile_features(ztermy_window_hit_test_tests PRIVATE cxx_std_23)
    target_include_directories(ztermy_window_hit_test_tests PRIVATE src)
    target_link_libraries(ztermy_window_hit_test_tests PRIVATE Qt6::Test dwmapi user32)

    if(MSVC)
        target_compile_options(ztermy_window_hit_test_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME window-hit-test COMMAND ztermy_window_hit_test_tests)

    qt_add_executable(ztermy_conpty_process_tests
        tests/conpty_process_tests.cpp
    )

    target_compile_features(ztermy_conpty_process_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_conpty_process_tests PRIVATE
        ztermy_terminal_transport
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_conpty_process_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME conpty-process COMMAND ztermy_conpty_process_tests)

    # Explicit research-only A/B target; does not change ztermy's runtime or packaging.
    set(ZTERMY_CONPTY_PROBE_PACKAGE "" CACHE PATH "Extracted official ConPTY package for isolated transport comparison")
    if(ZTERMY_CONPTY_PROBE_PACKAGE)
        qt_add_executable(ztermy_conpty_runtime_probe EXCLUDE_FROM_ALL
            tests/conpty_process_tests.cpp
            src/infrastructure/terminal/ConPtyProcess.cpp)
        target_compile_features(ztermy_conpty_runtime_probe PRIVATE cxx_std_23)
        target_include_directories(ztermy_conpty_runtime_probe PRIVATE src "${ZTERMY_GENERATED_DIRECTORY}" "${ZTERMY_CONPTY_PROBE_PACKAGE}/inc")
        target_compile_definitions(ztermy_conpty_runtime_probe PRIVATE
            ZTERMY_CONPTY_REDISTRIBUTABLE_PROBE NOMINMAX UNICODE _UNICODE WIN32_LEAN_AND_MEAN)
        target_compile_options(ztermy_conpty_runtime_probe PRIVATE /permissive- /utf-8 /W4 /Zc:__cplusplus)
        target_link_libraries(ztermy_conpty_runtime_probe PRIVATE Qt6::Test Advapi32 Userenv
            "${ZTERMY_CONPTY_PROBE_PACKAGE}/runtimes/win-x64/lib/uap10.0/conpty.lib")
        set_target_properties(ztermy_conpty_runtime_probe PROPERTIES
            RUNTIME_OUTPUT_DIRECTORY "${CMAKE_CURRENT_BINARY_DIR}/conpty-probe")
        add_custom_command(TARGET ztermy_conpty_runtime_probe POST_BUILD
            COMMAND "${CMAKE_COMMAND}" -E copy_if_different
                "$<TARGET_FILE:Qt6::Core>" "$<TARGET_FILE:Qt6::Test>"
                "$<TARGET_FILE_DIR:ztermy_conpty_runtime_probe>"
            COMMAND "${CMAKE_COMMAND}" -E copy_if_different
                "${ZTERMY_CONPTY_PROBE_PACKAGE}/runtimes/win-x64/native/conpty.dll"
                "$<TARGET_FILE_DIR:ztermy_conpty_runtime_probe>/conpty.dll"
            COMMAND "${CMAKE_COMMAND}" -E copy_if_different
                "${ZTERMY_CONPTY_PROBE_PACKAGE}/build/native/runtimes/x64/OpenConsole.exe"
                "$<TARGET_FILE_DIR:ztermy_conpty_runtime_probe>/OpenConsole.exe"
            VERBATIM)
    endif()

    qt_add_executable(ztermy_windows_local_shell_catalog_tests
        tests/windows_local_shell_catalog_tests.cpp
        src/application/terminal/WindowsLocalShellCatalog.cpp
    )
    target_compile_features(ztermy_windows_local_shell_catalog_tests PRIVATE cxx_std_23)
    target_include_directories(ztermy_windows_local_shell_catalog_tests PRIVATE src)
    target_link_libraries(ztermy_windows_local_shell_catalog_tests PRIVATE Qt6::Core Qt6::Test)
    if(MSVC)
        target_compile_options(ztermy_windows_local_shell_catalog_tests PRIVATE /permissive- /utf-8 /W4 /Zc:__cplusplus)
        target_compile_definitions(ztermy_windows_local_shell_catalog_tests PRIVATE NOMINMAX UNICODE WIN32_LEAN_AND_MEAN _UNICODE)
    endif()
    add_test(NAME windows-local-shell-catalog COMMAND ztermy_windows_local_shell_catalog_tests)

    qt_add_executable(ztermy_ssh_runtime_tests
        tests/ssh_runtime_tests.cpp
    )

    target_compile_features(ztermy_ssh_runtime_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ssh_runtime_tests PRIVATE
        ztermy_ssh_transport
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ssh_runtime_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ssh-runtime COMMAND ztermy_ssh_runtime_tests)

    qt_add_executable(ztermy_ssh_connection_state_tests
        tests/ssh_connection_state_tests.cpp
    )

    target_compile_features(ztermy_ssh_connection_state_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ssh_connection_state_tests PRIVATE
        ztermy_ssh_domain
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ssh_connection_state_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ssh-connection-state COMMAND ztermy_ssh_connection_state_tests)

    qt_add_executable(ztermy_ssh_host_key_tests
        tests/ssh_host_key_tests.cpp
    )

    target_compile_features(ztermy_ssh_host_key_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ssh_host_key_tests PRIVATE
        ztermy_ssh_domain
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ssh_host_key_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ssh-host-key COMMAND ztermy_ssh_host_key_tests)

    qt_add_executable(ztermy_known_hosts_store_tests
        tests/known_hosts_store_tests.cpp
    )

    target_compile_features(ztermy_known_hosts_store_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_known_hosts_store_tests PRIVATE
        ztermy_ssh_persistence
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_known_hosts_store_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME known-hosts-store COMMAND ztermy_known_hosts_store_tests)

    qt_add_executable(ztermy_open_ssh_config_importer_tests
        tests/open_ssh_config_importer_tests.cpp
    )
    target_compile_features(ztermy_open_ssh_config_importer_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_open_ssh_config_importer_tests PRIVATE ztermy_ssh_persistence Qt6::Test)
    if(MSVC)
        target_compile_options(ztermy_open_ssh_config_importer_tests PRIVATE /W4 /permissive- /utf-8)
    endif()
    add_test(NAME open-ssh-config-importer COMMAND ztermy_open_ssh_config_importer_tests)

    qt_add_executable(ztermy_local_file_browser_controller_tests
        tests/local_file_browser_controller_tests.cpp
    )
    target_compile_features(ztermy_local_file_browser_controller_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_local_file_browser_controller_tests PRIVATE ztermy_application_controller Qt6::Network Qt6::Test)
    if(MSVC)
        target_compile_options(ztermy_local_file_browser_controller_tests PRIVATE /W4 /permissive- /utf-8)
    endif()
    add_test(NAME local-file-browser-controller COMMAND ztermy_local_file_browser_controller_tests)

    qt_add_executable(ztermy_known_hosts_controller_tests
        tests/known_hosts_controller_tests.cpp
    )

    target_compile_features(ztermy_known_hosts_controller_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_known_hosts_controller_tests PRIVATE
        ztermy_known_hosts_application
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_known_hosts_controller_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME known-hosts-controller COMMAND ztermy_known_hosts_controller_tests)

    qt_add_executable(ztermy_ssh_keychain_store_tests
        tests/ssh_keychain_store_tests.cpp
    )

    target_compile_features(ztermy_ssh_keychain_store_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ssh_keychain_store_tests PRIVATE
        ztermy_ssh_persistence
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ssh_keychain_store_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ssh-keychain-store COMMAND ztermy_ssh_keychain_store_tests)

    qt_add_executable(ztermy_ssh_identity_resolver_tests
        tests/ssh_identity_resolver_tests.cpp
    )

    target_compile_features(ztermy_ssh_identity_resolver_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ssh_identity_resolver_tests PRIVATE
        ztermy_ssh_domain
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ssh_identity_resolver_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ssh-identity-resolver COMMAND ztermy_ssh_identity_resolver_tests)

    qt_add_executable(ztermy_ssh_keychain_migration_tests
        tests/ssh_keychain_migration_tests.cpp
    )

    target_compile_features(ztermy_ssh_keychain_migration_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ssh_keychain_migration_tests PRIVATE
        ztermy_keychain_application
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ssh_keychain_migration_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ssh-keychain-migration COMMAND ztermy_ssh_keychain_migration_tests)

    qt_add_executable(ztermy_keychain_controller_tests
        tests/keychain_controller_tests.cpp
    )
    target_compile_features(ztermy_keychain_controller_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_keychain_controller_tests PRIVATE
        ztermy_keychain_application
        ztermy_credential_vault
        Qt6::Test
    )
    if(MSVC)
        target_compile_options(ztermy_keychain_controller_tests PRIVATE
            /W4
            /permissive-
            /utf-8
        )
    endif()
    add_test(NAME keychain-controller COMMAND ztermy_keychain_controller_tests)

    qt_add_executable(ztermy_connection_history_tests
        tests/connection_history_tests.cpp
    )
    target_compile_features(ztermy_connection_history_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_connection_history_tests PRIVATE
        ztermy_session_logging
        Qt6::Test
    )
    if(MSVC)
        target_compile_options(ztermy_connection_history_tests PRIVATE
            /W4
            /permissive-
            /utf-8
        )
    endif()
    add_test(NAME connection-history COMMAND ztermy_connection_history_tests)

    qt_add_executable(ztermy_ssh_profile_store_tests
        tests/ssh_profile_store_tests.cpp
    )

    target_compile_features(ztermy_ssh_profile_store_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ssh_profile_store_tests PRIVATE
        ztermy_ssh_persistence
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ssh_profile_store_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ssh-profile-store COMMAND ztermy_ssh_profile_store_tests)

    qt_add_executable(ztermy_ssh_target_tests
        tests/ssh_target_tests.cpp
    )

    target_compile_features(ztermy_ssh_target_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ssh_target_tests PRIVATE
        ztermy_ssh_domain
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ssh_target_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ssh-target COMMAND ztermy_ssh_target_tests)

    qt_add_executable(ztermy_windows_tcp_socket_tests
        tests/windows_tcp_socket_tests.cpp
    )

    target_compile_features(ztermy_windows_tcp_socket_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_windows_tcp_socket_tests PRIVATE
        ztermy_ssh_transport
        Qt6::Network
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_windows_tcp_socket_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME windows-tcp-socket COMMAND ztermy_windows_tcp_socket_tests)

    qt_add_executable(ztermy_explicit_proxy_tunnel_tests
        tests/explicit_proxy_tunnel_tests.cpp
    )

    target_compile_features(ztermy_explicit_proxy_tunnel_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_explicit_proxy_tunnel_tests PRIVATE
        ztermy_ssh_transport
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_explicit_proxy_tunnel_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME explicit-proxy-tunnel COMMAND ztermy_explicit_proxy_tunnel_tests)

    qt_add_executable(ztermy_ssh_handshake_tests
        tests/ssh_handshake_tests.cpp
    )

    target_compile_features(ztermy_ssh_handshake_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ssh_handshake_tests PRIVATE
        ztermy_ssh_transport
        Qt6::Network
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ssh_handshake_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ssh-handshake COMMAND ztermy_ssh_handshake_tests)

    qt_add_executable(ztermy_ssh_connection_bootstrap_tests
        tests/ssh_connection_bootstrap_tests.cpp
    )

    target_compile_features(ztermy_ssh_connection_bootstrap_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ssh_connection_bootstrap_tests PRIVATE
        ztermy_ssh_connection
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ssh_connection_bootstrap_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ssh-connection-bootstrap COMMAND ztermy_ssh_connection_bootstrap_tests)

    qt_add_executable(ztermy_ssh_real_host_tests
        tests/ssh_real_host_tests.cpp
    )

    target_compile_features(ztermy_ssh_real_host_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ssh_real_host_tests PRIVATE
        ztermy_ssh_connection
        ztermy_ssh_transport
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ssh_real_host_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ssh-real-host COMMAND ztermy_ssh_real_host_tests)

    qt_add_executable(ztermy_ssh_terminal_session_tests
        tests/ssh_terminal_session_tests.cpp
    )

    target_compile_features(ztermy_ssh_terminal_session_tests PRIVATE cxx_std_23)
    set_target_properties(ztermy_ssh_terminal_session_tests PROPERTIES
        WIN32_EXECUTABLE FALSE
    )
    target_link_libraries(ztermy_ssh_terminal_session_tests PRIVATE
        ztermy_ssh_session
        Qt6::Network
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ssh_terminal_session_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ssh-terminal-session COMMAND ztermy_ssh_terminal_session_tests -o -,txt)

    qt_add_executable(ztermy_terminal_engine_tests
        tests/terminal_engine_tests.cpp
    )
    if(WIN32)
        add_executable(ztermy_leak_detector_probe EXCLUDE_FROM_ALL tools/leak_detector_probe.cpp)
        target_compile_features(ztermy_leak_detector_probe PRIVATE cxx_std_23)
        add_executable(ztermy_qt_heap_lifetime_probe EXCLUDE_FROM_ALL
            tools/qt_heap_lifetime_probe.cpp src/ui/icons/SvgIconImageProvider.cpp)
        target_compile_features(ztermy_qt_heap_lifetime_probe PRIVATE cxx_std_23)
        target_include_directories(ztermy_qt_heap_lifetime_probe PRIVATE src)
        target_compile_definitions(ztermy_qt_heap_lifetime_probe PRIVATE
            ZTERMY_PROBE_ICON_DIRECTORY="${CMAKE_CURRENT_SOURCE_DIR}/resources/icons")
        target_link_libraries(ztermy_qt_heap_lifetime_probe PRIVATE Qt6::Core Qt6::Quick Qt6::Svg)
        add_executable(ztermy_terminal_image_memory_probe EXCLUDE_FROM_ALL
            tools/terminal_image_memory_probe.cpp)
        target_compile_features(ztermy_terminal_image_memory_probe PRIVATE cxx_std_23)
        target_link_libraries(ztermy_terminal_image_memory_probe PRIVATE
            ztermy_terminal_engine ghostty-vt-static Qt6::Core Psapi)
    endif()

    target_compile_features(ztermy_terminal_engine_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_terminal_engine_tests PRIVATE
        ghostty-vt-static
        ztermy_terminal_engine
        ztermy_terminal_image_codec
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_terminal_engine_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME terminal-engine COMMAND ztermy_terminal_engine_tests)

    qt_add_executable(ztermy_command_block_store_tests
        tests/command_block_store_tests.cpp
    )

    target_compile_features(ztermy_command_block_store_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_command_block_store_tests PRIVATE
        ztermy_terminal_engine
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_command_block_store_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME command-block-store COMMAND ztermy_command_block_store_tests)

    qt_add_executable(ztermy_shell_integration_decoder_tests
        tests/shell_integration_decoder_tests.cpp
    )

    target_compile_features(ztermy_shell_integration_decoder_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_shell_integration_decoder_tests PRIVATE
        ztermy_terminal_engine
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_shell_integration_decoder_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME shell-integration-decoder COMMAND ztermy_shell_integration_decoder_tests)

    qt_add_executable(ztermy_command_block_assembler_tests
        tests/command_block_assembler_tests.cpp
    )

    target_compile_features(ztermy_command_block_assembler_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_command_block_assembler_tests PRIVATE
        ztermy_terminal_engine
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_command_block_assembler_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME command-block-assembler COMMAND ztermy_command_block_assembler_tests)

    qt_add_executable(ztermy_semantic_terminal_observer_tests
        tests/semantic_terminal_observer_tests.cpp
    )

    target_compile_features(ztermy_semantic_terminal_observer_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_semantic_terminal_observer_tests PRIVATE
        ztermy_terminal_engine
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_semantic_terminal_observer_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME semantic-terminal-observer COMMAND ztermy_semantic_terminal_observer_tests)

    qt_add_executable(ztermy_ai_stream_parser_tests
        tests/ai_stream_parser_tests.cpp
    )

    target_compile_features(ztermy_ai_stream_parser_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_stream_parser_tests PRIVATE
        ztermy_ai_domain
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_stream_parser_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-stream-parser COMMAND ztermy_ai_stream_parser_tests)

    qt_add_executable(ztermy_mcp_tool_registry_tests
        tests/mcp_tool_registry_tests.cpp
    )

    target_compile_features(ztermy_mcp_tool_registry_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_mcp_tool_registry_tests PRIVATE
        ztermy_ai_domain
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_mcp_tool_registry_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME mcp-tool-registry COMMAND ztermy_mcp_tool_registry_tests)

    qt_add_executable(ztermy_mcp_json_rpc_protocol_tests
        tests/mcp_json_rpc_protocol_tests.cpp
    )

    target_compile_features(ztermy_mcp_json_rpc_protocol_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_mcp_json_rpc_protocol_tests PRIVATE
        ztermy_mcp_protocol
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_mcp_json_rpc_protocol_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME mcp-json-rpc-protocol COMMAND ztermy_mcp_json_rpc_protocol_tests)

    add_executable(ztermy_mcp_test_server tests/mcp_test_server.cpp)
    target_compile_features(ztermy_mcp_test_server PRIVATE cxx_std_23)

    qt_add_executable(ztermy_mcp_stdio_client_tests
        tests/mcp_stdio_client_tests.cpp
    )

    target_compile_features(ztermy_mcp_stdio_client_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_mcp_stdio_client_tests PRIVATE
        ztermy_mcp_protocol
        Qt6::Test
    )
    add_dependencies(ztermy_mcp_stdio_client_tests ztermy_mcp_test_server)

    if(MSVC)
        target_compile_options(ztermy_mcp_stdio_client_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME mcp-stdio-client COMMAND ztermy_mcp_stdio_client_tests)

    qt_add_executable(ztermy_mcp_server_store_tests
        tests/mcp_server_store_tests.cpp
    )

    target_compile_features(ztermy_mcp_server_store_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_mcp_server_store_tests PRIVATE
        ztermy_mcp_protocol
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_mcp_server_store_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME mcp-server-store COMMAND ztermy_mcp_server_store_tests)

    qt_add_executable(ztermy_mcp_runtime_manager_tests
        tests/mcp_runtime_manager_tests.cpp
    )

    target_compile_features(ztermy_mcp_runtime_manager_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_mcp_runtime_manager_tests PRIVATE
        ztermy_ai_application
        Qt6::Test
    )
    add_dependencies(ztermy_mcp_runtime_manager_tests ztermy_mcp_test_server)

    if(MSVC)
        target_compile_options(ztermy_mcp_runtime_manager_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME mcp-runtime-manager COMMAND ztermy_mcp_runtime_manager_tests)

    qt_add_executable(ztermy_ai_mcp_lifecycle_stress_tests
        tests/ai_mcp_lifecycle_stress_tests.cpp
    )

    target_compile_features(ztermy_ai_mcp_lifecycle_stress_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_mcp_lifecycle_stress_tests PRIVATE
        ztermy_ai_application
        Qt6::Test
    )
    add_dependencies(ztermy_ai_mcp_lifecycle_stress_tests ztermy_mcp_test_server)

    if(MSVC)
        target_compile_options(ztermy_ai_mcp_lifecycle_stress_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-mcp-lifecycle-stress COMMAND ztermy_ai_mcp_lifecycle_stress_tests)
    set_tests_properties(ai-mcp-lifecycle-stress PROPERTIES LABELS "ai;stress" TIMEOUT 120)

    set(ZTERMY_AI_SOAK_SECONDS "120" CACHE STRING "Duration of the provider-independent AI concurrency soak")
    add_custom_target(ztermy_ai_concurrency_soak
        COMMAND
            "${ZTERMY_PWSH_EXECUTABLE}" -NoProfile -File
            "${CMAKE_CURRENT_SOURCE_DIR}/scripts/run_ai_concurrency_soak.ps1"
            -BuildDirectory "${CMAKE_CURRENT_BINARY_DIR}"
            -DurationSeconds "${ZTERMY_AI_SOAK_SECONDS}"
            -ReportPath "${CMAKE_CURRENT_BINARY_DIR}/ai-concurrency-soak.json"
        DEPENDS
            ztermy_ai_mcp_lifecycle_stress_tests
            ztermy_ai_turn_runner_tests
            ztermy_ai_agent_guard_tests
            ztermy_ai_tool_dispatch_ledger_tests
            ztermy_ai_read_tool_dispatcher_tests
            ztermy_ai_terminal_frame_tracker_tests
            ztermy_provider_http_client_tests
            ztermy_mcp_stdio_client_tests
            ztermy_mcp_runtime_manager_tests
        COMMENT "Running the bounded provider-independent AI concurrency and cancellation soak"
        USES_TERMINAL
        VERBATIM
    )

    qt_add_executable(ztermy_provider_stream_mapper_tests
        tests/provider_stream_mapper_tests.cpp
    )

    target_compile_features(ztermy_provider_stream_mapper_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_provider_stream_mapper_tests PRIVATE
        ztermy_ai_provider
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_provider_stream_mapper_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME provider-stream-mapper COMMAND ztermy_provider_stream_mapper_tests)

    qt_add_executable(ztermy_provider_request_factory_tests
        tests/provider_request_factory_tests.cpp
    )

    target_compile_features(ztermy_provider_request_factory_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_provider_request_factory_tests PRIVATE
        ztermy_ai_provider
        Qt6::Network
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_provider_request_factory_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME provider-request-factory COMMAND ztermy_provider_request_factory_tests)

    qt_add_executable(ztermy_openai_subscription_auth_protocol_tests
        tests/openai_subscription_auth_protocol_tests.cpp
    )

    target_compile_features(ztermy_openai_subscription_auth_protocol_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_openai_subscription_auth_protocol_tests PRIVATE
        ztermy_ai_provider
        Qt6::Network
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_openai_subscription_auth_protocol_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME openai-subscription-auth-protocol COMMAND ztermy_openai_subscription_auth_protocol_tests)

    qt_add_executable(ztermy_ai_trace_sanitizer_tests
        tests/ai_trace_sanitizer_tests.cpp
    )

    target_compile_features(ztermy_ai_trace_sanitizer_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_trace_sanitizer_tests PRIVATE
        ztermy_ai_provider
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_trace_sanitizer_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-trace-sanitizer COMMAND ztermy_ai_trace_sanitizer_tests)

    qt_add_executable(ztermy_ai_evaluation_harness_tests
        tests/ai_evaluation_harness_tests.cpp
    )

    target_compile_features(ztermy_ai_evaluation_harness_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_evaluation_harness_tests PRIVATE
        ztermy_ai_evaluation
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_evaluation_harness_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-evaluation-harness COMMAND ztermy_ai_evaluation_harness_tests)

    qt_add_executable(ztermy_ai_privacy_diagnostics_tests
        tests/ai_privacy_diagnostics_tests.cpp
    )

    target_compile_features(ztermy_ai_privacy_diagnostics_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_privacy_diagnostics_tests PRIVATE
        ztermy_ai_application
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_privacy_diagnostics_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-privacy-diagnostics COMMAND ztermy_ai_privacy_diagnostics_tests)

    qt_add_executable(ztermy_provider_http_client_tests
        tests/provider_http_client_tests.cpp
    )

    target_compile_features(ztermy_provider_http_client_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_provider_http_client_tests PRIVATE
        ztermy_ai_provider
        ztermy_credential_vault
        Qt6::Network
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_provider_http_client_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME provider-http-client COMMAND ztermy_provider_http_client_tests)

    qt_add_executable(ztermy_ai_provider_retry_policy_tests
        tests/ai_provider_retry_policy_tests.cpp
    )

    target_compile_features(ztermy_ai_provider_retry_policy_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_provider_retry_policy_tests PRIVATE
        ztermy_ai_domain
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_provider_retry_policy_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-provider-retry-policy COMMAND ztermy_ai_provider_retry_policy_tests)

    qt_add_executable(ztermy_ai_permission_policy_tests
        tests/ai_permission_policy_tests.cpp
    )

    target_compile_features(ztermy_ai_permission_policy_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_permission_policy_tests PRIVATE
        ztermy_ai_domain
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_permission_policy_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-permission-policy COMMAND ztermy_ai_permission_policy_tests)

    qt_add_executable(ztermy_ai_permission_rule_store_tests
        tests/ai_permission_rule_store_tests.cpp
    )

    target_compile_features(ztermy_ai_permission_rule_store_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_permission_rule_store_tests PRIVATE
        ztermy_ai_permission_store
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_permission_rule_store_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-permission-rule-store COMMAND ztermy_ai_permission_rule_store_tests)

    qt_add_executable(ztermy_ai_quick_message_store_tests
        tests/ai_quick_message_store_tests.cpp
    )

    target_compile_features(ztermy_ai_quick_message_store_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_quick_message_store_tests PRIVATE
        ztermy_ai_quick_message_store
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_quick_message_store_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-quick-message-store COMMAND ztermy_ai_quick_message_store_tests)

    qt_add_executable(ztermy_ai_user_skill_catalog_tests
        tests/ai_user_skill_catalog_tests.cpp
    )

    target_compile_features(ztermy_ai_user_skill_catalog_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_user_skill_catalog_tests PRIVATE
        ztermy_ai_user_skill_catalog
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_user_skill_catalog_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-user-skill-catalog COMMAND ztermy_ai_user_skill_catalog_tests)

    qt_add_executable(ztermy_ai_user_skill_tool_tests
        tests/ai_user_skill_tool_tests.cpp
    )

    target_compile_features(ztermy_ai_user_skill_tool_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_user_skill_tool_tests PRIVATE
        ztermy_ai_application
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_user_skill_tool_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-user-skill-tool COMMAND ztermy_ai_user_skill_tool_tests)

    qt_add_executable(ztermy_ai_tool_dispatch_ledger_tests
        tests/ai_tool_dispatch_ledger_tests.cpp
    )

    target_compile_features(ztermy_ai_tool_dispatch_ledger_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_tool_dispatch_ledger_tests PRIVATE
        ztermy_ai_domain
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_tool_dispatch_ledger_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-tool-dispatch-ledger COMMAND ztermy_ai_tool_dispatch_ledger_tests)

    qt_add_executable(ztermy_ai_agent_guard_tests
        tests/ai_agent_guard_tests.cpp
    )

    target_compile_features(ztermy_ai_agent_guard_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_agent_guard_tests PRIVATE
        ztermy_ai_domain
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_agent_guard_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-agent-guard COMMAND ztermy_ai_agent_guard_tests)

    qt_add_executable(ztermy_ai_command_tracker_tests
        tests/ai_command_tracker_tests.cpp
    )

    target_compile_features(ztermy_ai_command_tracker_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_command_tracker_tests PRIVATE
        ztermy_ai_context
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_command_tracker_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-command-tracker COMMAND ztermy_ai_command_tracker_tests)

    qt_add_executable(ztermy_ai_terminal_frame_tracker_tests
        tests/ai_terminal_frame_tracker_tests.cpp
    )

    target_compile_features(ztermy_ai_terminal_frame_tracker_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_terminal_frame_tracker_tests PRIVATE
        ztermy_ai_context
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_terminal_frame_tracker_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-terminal-frame-tracker COMMAND ztermy_ai_terminal_frame_tracker_tests)

    qt_add_executable(ztermy_ai_terminal_capability_adapter_tests
        tests/ai_terminal_capability_adapter_tests.cpp
    )

    target_compile_features(ztermy_ai_terminal_capability_adapter_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_terminal_capability_adapter_tests PRIVATE
        ztermy_ai_context
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_terminal_capability_adapter_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-terminal-capability-adapter COMMAND ztermy_ai_terminal_capability_adapter_tests)

    qt_add_executable(ztermy_ai_terminal_frame_tool_tests
        tests/ai_terminal_frame_tool_tests.cpp
    )

    target_compile_features(ztermy_ai_terminal_frame_tool_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_terminal_frame_tool_tests PRIVATE
        ztermy_ai_application
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_terminal_frame_tool_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-terminal-frame-tool COMMAND ztermy_ai_terminal_frame_tool_tests)

    qt_add_executable(ztermy_ai_usage_reporting_tests
        tests/ai_usage_reporting_tests.cpp
    )

    target_compile_features(ztermy_ai_usage_reporting_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_usage_reporting_tests PRIVATE
        ztermy_ai_domain
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_usage_reporting_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-usage-reporting COMMAND ztermy_ai_usage_reporting_tests)

    qt_add_executable(ztermy_ai_turn_runner_tests
        tests/ai_turn_runner_tests.cpp
    )

    target_compile_features(ztermy_ai_turn_runner_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_turn_runner_tests PRIVATE
        ztermy_ai_application
        Qt6::Network
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_turn_runner_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-turn-runner COMMAND ztermy_ai_turn_runner_tests)

    qt_add_executable(ztermy_ai_system_prompt_builder_tests
        tests/ai_system_prompt_builder_tests.cpp
    )

    target_compile_features(ztermy_ai_system_prompt_builder_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_system_prompt_builder_tests PRIVATE
        ztermy_ai_application
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_system_prompt_builder_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-system-prompt-builder COMMAND ztermy_ai_system_prompt_builder_tests)

    qt_add_executable(ztermy_ai_context_compactor_tests
        tests/ai_context_compactor_tests.cpp
    )

    target_compile_features(ztermy_ai_context_compactor_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_context_compactor_tests PRIVATE
        ztermy_ai_domain
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_context_compactor_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-context-compactor COMMAND ztermy_ai_context_compactor_tests)

    qt_add_executable(ztermy_ai_provider_replay_codec_tests
        tests/ai_provider_replay_codec_tests.cpp
    )

    target_compile_features(ztermy_ai_provider_replay_codec_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_provider_replay_codec_tests PRIVATE
        ztermy_ai_domain
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_provider_replay_codec_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-provider-replay-codec COMMAND ztermy_ai_provider_replay_codec_tests)

    qt_add_executable(ztermy_ai_command_echo_tests
        tests/ai_command_echo_tests.cpp
    )

    target_compile_features(ztermy_ai_command_echo_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_command_echo_tests PRIVATE
        ztermy_ai_domain
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_command_echo_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-command-echo COMMAND ztermy_ai_command_echo_tests)

    qt_add_executable(ztermy_ai_action_tool_dispatcher_tests
        tests/ai_action_tool_dispatcher_tests.cpp
    )

    target_compile_features(ztermy_ai_action_tool_dispatcher_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_action_tool_dispatcher_tests PRIVATE
        ztermy_ai_application
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_action_tool_dispatcher_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-action-tool-dispatcher COMMAND ztermy_ai_action_tool_dispatcher_tests)

    qt_add_executable(ztermy_ai_wait_command_tool_tests
        tests/ai_wait_command_tool_tests.cpp
    )

    target_compile_features(ztermy_ai_wait_command_tool_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_wait_command_tool_tests PRIVATE
        ztermy_ai_application
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_wait_command_tool_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-wait-command-tool COMMAND ztermy_ai_wait_command_tool_tests)

    qt_add_executable(ztermy_ai_sftp_read_tool_tests
        tests/ai_sftp_read_tool_tests.cpp
    )

    target_compile_features(ztermy_ai_sftp_read_tool_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_sftp_read_tool_tests PRIVATE
        ztermy_ai_application
        Qt6::Test
    )
    if(MSVC)
        target_compile_options(ztermy_ai_sftp_read_tool_tests PRIVATE
            /W4 /WX /permissive- /utf-8 /Zc:__cplusplus
        )
    endif()
    add_test(NAME ai-sftp-read-tool COMMAND ztermy_ai_sftp_read_tool_tests)

    qt_add_executable(ztermy_ai_sftp_list_tool_tests
        tests/ai_sftp_list_tool_tests.cpp
    )
    target_compile_features(ztermy_ai_sftp_list_tool_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_sftp_list_tool_tests PRIVATE ztermy_ai_application Qt6::Test)
    if(MSVC)
        target_compile_options(ztermy_ai_sftp_list_tool_tests PRIVATE
            /W4 /WX /permissive- /utf-8 /Zc:__cplusplus
        )
    endif()
    add_test(NAME ai-sftp-list-tool COMMAND ztermy_ai_sftp_list_tool_tests)


    qt_add_executable(ztermy_ai_terminal_output_tool_tests
        tests/ai_terminal_output_tool_tests.cpp
    )
    target_compile_features(ztermy_ai_terminal_output_tool_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_terminal_output_tool_tests PRIVATE ztermy_ai_application Qt6::Test)
    if(MSVC)
        target_compile_options(ztermy_ai_terminal_output_tool_tests PRIVATE
            /W4 /WX /permissive- /utf-8 /Zc:__cplusplus
        )
    endif()
    add_test(NAME ai-terminal-output-tool COMMAND ztermy_ai_terminal_output_tool_tests)

    qt_add_executable(ztermy_ai_activity_model_tests
        tests/ai_activity_model_tests.cpp
    )

    target_compile_features(ztermy_ai_activity_model_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_activity_model_tests PRIVATE
        ztermy_ai_application
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_activity_model_tests PRIVATE
            /permissive-
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-activity-model COMMAND ztermy_ai_activity_model_tests)

    qt_add_executable(ztermy_ai_conversation_store_tests
        tests/ai_conversation_store_tests.cpp
    )

    target_compile_features(ztermy_ai_conversation_store_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_conversation_store_tests PRIVATE
        ztermy_ai_conversation_store
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_conversation_store_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-conversation-store COMMAND ztermy_ai_conversation_store_tests)

    qt_add_executable(ztermy_ai_conversation_history_model_tests
        tests/ai_conversation_history_model_tests.cpp
    )

    target_compile_features(ztermy_ai_conversation_history_model_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_conversation_history_model_tests PRIVATE
        ztermy_ai_application
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_conversation_history_model_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-conversation-history-model COMMAND ztermy_ai_conversation_history_model_tests)

    qt_add_executable(ztermy_ai_conversation_model_tests
        tests/ai_conversation_model_tests.cpp
    )

    target_compile_features(ztermy_ai_conversation_model_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_conversation_model_tests PRIVATE
        ztermy_ai_application
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_conversation_model_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-conversation-model COMMAND ztermy_ai_conversation_model_tests)

    qt_add_executable(ztermy_ai_read_tool_dispatcher_tests
        tests/ai_read_tool_dispatcher_tests.cpp
    )

    target_compile_features(ztermy_ai_read_tool_dispatcher_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_read_tool_dispatcher_tests PRIVATE
        ztermy_ai_application
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_read_tool_dispatcher_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-read-tool-dispatcher COMMAND ztermy_ai_read_tool_dispatcher_tests)

    qt_add_executable(ztermy_ai_native_tool_catalog_tests
        tests/ai_native_tool_catalog_tests.cpp
    )

    target_compile_features(ztermy_ai_native_tool_catalog_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_native_tool_catalog_tests PRIVATE
        ztermy_ai_application
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_native_tool_catalog_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-native-tool-catalog COMMAND ztermy_ai_native_tool_catalog_tests)

    qt_add_executable(ztermy_ai_context_broker_tests
        tests/ai_context_broker_tests.cpp
    )

    target_compile_features(ztermy_ai_context_broker_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_context_broker_tests PRIVATE
        ztermy_ai_context
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_context_broker_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-context-broker COMMAND ztermy_ai_context_broker_tests)

    qt_add_executable(ztermy_ai_read_tools_tests
        tests/ai_read_tools_tests.cpp
    )

    target_compile_features(ztermy_ai_read_tools_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_read_tools_tests PRIVATE
        ztermy_ai_context
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_read_tools_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-read-tools COMMAND ztermy_ai_read_tools_tests)

    qt_add_executable(ztermy_ai_context_redactor_tests
        tests/ai_context_redactor_tests.cpp
    )

    target_compile_features(ztermy_ai_context_redactor_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_context_redactor_tests PRIVATE
        ztermy_ai_context
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_context_redactor_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-context-redactor COMMAND ztermy_ai_context_redactor_tests)

    qt_add_executable(ztermy_ai_context_serializer_tests
        tests/ai_context_serializer_tests.cpp
    )

    target_compile_features(ztermy_ai_context_serializer_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_context_serializer_tests PRIVATE
        ztermy_ai_context
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_context_serializer_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-context-serializer COMMAND ztermy_ai_context_serializer_tests)

    qt_add_executable(ztermy_local_terminal_session_tests
        tests/local_terminal_session_tests.cpp
    )

    target_compile_features(ztermy_local_terminal_session_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_local_terminal_session_tests PRIVATE
        ztermy_terminal_session
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_local_terminal_session_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME local-terminal-session COMMAND ztermy_local_terminal_session_tests)
    set_tests_properties(local-terminal-session PROPERTIES
        TIMEOUT 3900
        ENVIRONMENT "QTEST_FUNCTION_TIMEOUT=3600000"
    )

    qt_add_executable(ztermy_ai_agent_scenario_tests
        tests/ai_agent_scenario_tests.cpp
    )

    target_compile_features(ztermy_ai_agent_scenario_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_ai_agent_scenario_tests PRIVATE
        ztermy_ai_application
        ztermy_terminal_session
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_agent_scenario_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-agent-scenario COMMAND ztermy_ai_agent_scenario_tests)
    set_tests_properties(ai-agent-scenario PROPERTIES TIMEOUT 60)

    qt_add_executable(ztermy_ai_agent_real_host_tests
        tests/ai_agent_real_host_tests.cpp
    )

    target_compile_features(ztermy_ai_agent_real_host_tests PRIVATE cxx_std_23)
    set_target_properties(ztermy_ai_agent_real_host_tests PROPERTIES
        WIN32_EXECUTABLE FALSE
    )
    target_link_libraries(ztermy_ai_agent_real_host_tests PRIVATE
        ztermy_ai_application
        ztermy_ssh_session
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_ai_agent_real_host_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME ai-agent-real-host COMMAND ztermy_ai_agent_real_host_tests -o -,txt)
    set_tests_properties(ai-agent-real-host PROPERTIES LABELS "ai;real-host" TIMEOUT 60)

    set(ZTERMY_TERMINAL_SOAK_SECONDS "1800" CACHE STRING
        "Duration of the local terminal stability soak")
    add_custom_target(ztermy_terminal_stability_soak
        COMMAND
            "${ZTERMY_PWSH_EXECUTABLE}" -NoProfile -File
            "${CMAKE_CURRENT_SOURCE_DIR}/scripts/run_terminal_stability_soak.ps1"
            -BuildDirectory "${CMAKE_CURRENT_BINARY_DIR}"
            -DurationSeconds "${ZTERMY_TERMINAL_SOAK_SECONDS}"
            -ReportPath "${CMAKE_CURRENT_BINARY_DIR}/terminal-stability-soak.json"
        DEPENDS ztermy_local_terminal_session_tests
        COMMENT "Running the bounded local terminal latency and lifecycle soak"
        USES_TERMINAL
        VERBATIM
    )

    qt_add_executable(ztermy_app_controller_tests
        tests/app_controller_tests.cpp
    )

    target_compile_features(ztermy_app_controller_tests PRIVATE cxx_std_23)
    target_include_directories(ztermy_app_controller_tests PRIVATE src)
    target_compile_definitions(ztermy_app_controller_tests PRIVATE
        NOMINMAX
        UNICODE
        WIN32_LEAN_AND_MEAN
        _UNICODE
    )
    target_link_libraries(ztermy_app_controller_tests PRIVATE
        ztermy_application_controller
        ztermy_ai_application
        ztermy_ai_context
        ztermy_ai_permission_store
        ztermy_ai_quick_message_store
        ztermy_ai_user_skill_catalog
        ztermy_application_actions
        ztermy_credential_vault
        ztermy_core_config
        ztermy_forwarding_persistence
        ztermy_forwarding_session
        ztermy_ssh_persistence
        ztermy_ssh_session
        ztermy_sftp_session
        ztermy_session_logging
        ztermy_terminal_session
        ztermy_terminal_ui
        ztermy_windows_clipboard
        ztermy_workbench_persistence
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_app_controller_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME app-controller COMMAND ztermy_app_controller_tests)

    qt_add_executable(ztermy_application_instance_tests
        tests/application_instance_tests.cpp
    )
    target_compile_features(ztermy_application_instance_tests PRIVATE cxx_std_23)
    target_include_directories(ztermy_application_instance_tests PRIVATE src)
    target_compile_definitions(ztermy_application_instance_tests PRIVATE
        NOMINMAX
        UNICODE
        WIN32_LEAN_AND_MEAN
        _UNICODE
    )
    target_link_libraries(ztermy_application_instance_tests PRIVATE
        ztermy_application_controller
        Qt6::Gui
        Qt6::Network
        Qt6::Test
    )
    if(MSVC)
        target_compile_options(ztermy_application_instance_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()
    add_test(NAME application-instance COMMAND ztermy_application_instance_tests)

    qt_add_executable(ztermy_windows_global_shortcut_tests
        tests/windows_global_shortcut_tests.cpp
        src/platform/windows/WindowsGlobalShortcut.cpp
        src/platform/windows/WindowsGlobalShortcut.h
    )
    target_compile_features(ztermy_windows_global_shortcut_tests PRIVATE cxx_std_23)
    target_include_directories(ztermy_windows_global_shortcut_tests PRIVATE src)
    target_compile_definitions(ztermy_windows_global_shortcut_tests PRIVATE NOMINMAX UNICODE WIN32_LEAN_AND_MEAN _UNICODE)
    target_link_libraries(ztermy_windows_global_shortcut_tests PRIVATE Qt6::Gui Qt6::Test user32)
    add_test(NAME windows-global-shortcut COMMAND ztermy_windows_global_shortcut_tests)
    qt_add_executable(ztermy_explorer_command_tests tests/explorer_command_tests.cpp)
    target_include_directories(ztermy_explorer_command_tests PRIVATE src)
    target_compile_features(ztermy_explorer_command_tests PRIVATE cxx_std_23)
    target_compile_definitions(ztermy_explorer_command_tests PRIVATE NOMINMAX UNICODE WIN32_LEAN_AND_MEAN _UNICODE)
    target_link_libraries(ztermy_explorer_command_tests PRIVATE Qt6::Test shell32 ole32 uuid)
    add_dependencies(ztermy_explorer_command_tests ztermy_explorer_command)
    if(MSVC)
        target_compile_options(ztermy_explorer_command_tests PRIVATE /utf-8 /permissive- /W4)
    endif()
    add_test(NAME explorer-command COMMAND ztermy_explorer_command_tests)
    qt_add_executable(ztermy_windows_taskbar_identity_tests
        tests/windows_taskbar_identity_tests.cpp
        src/platform/windows/WindowsTaskbarIdentity.cpp
        src/platform/windows/WindowsTaskbarIdentity.h
    )
    target_include_directories(ztermy_windows_taskbar_identity_tests PRIVATE src)
    target_compile_features(ztermy_windows_taskbar_identity_tests PRIVATE cxx_std_23)
    target_compile_definitions(ztermy_windows_taskbar_identity_tests PRIVATE NOMINMAX UNICODE WIN32_LEAN_AND_MEAN _UNICODE)
    target_link_libraries(ztermy_windows_taskbar_identity_tests PRIVATE Qt6::Test shell32 propsys ole32 uuid user32)
    if(MSVC)
        target_compile_options(ztermy_windows_taskbar_identity_tests PRIVATE /utf-8 /permissive- /W4)
    endif()
    add_test(NAME windows-taskbar-identity COMMAND ztermy_windows_taskbar_identity_tests)
    set_tests_properties(windows-global-shortcut PROPERTIES TIMEOUT 60 RUN_SERIAL TRUE)
    set_tests_properties(application-instance PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen")

    qt_add_executable(ztermy_window_state_tests
        tests/window_state_tests.cpp
    )
    target_compile_features(ztermy_window_state_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_window_state_tests PRIVATE
        ztermy_core_windowing
        Qt6::Test
    )
    if(MSVC)
        target_compile_options(ztermy_window_state_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()
    add_test(NAME window-state COMMAND ztermy_window_state_tests)
    set_tests_properties(window-state PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen")
    if(ZTERMY_STATIC_BUILD)
        # The offscreen platform is not a default static Qt plugin. These tests
        # explicitly select it; otherwise Qt stops in a fatal startup dialog.
        qt_import_plugins(ztermy_application_instance_tests INCLUDE Qt6::QOffscreenIntegrationPlugin)
        qt_import_plugins(ztermy_window_state_tests INCLUDE Qt6::QOffscreenIntegrationPlugin)
    endif()
    set_tests_properties(application-instance window-state PROPERTIES TIMEOUT 60)

    qt_add_executable(ztermy_windows_protected_clipboard_tests
        tests/windows_protected_clipboard_tests.cpp
    )
    target_compile_features(ztermy_windows_protected_clipboard_tests PRIVATE cxx_std_23)
    target_compile_definitions(ztermy_windows_protected_clipboard_tests PRIVATE
        NOMINMAX
        UNICODE
        WIN32_LEAN_AND_MEAN
        _UNICODE
    )
    target_link_libraries(ztermy_windows_protected_clipboard_tests PRIVATE
        ztermy_windows_clipboard
        Qt6::Test
        user32
    )
    if(MSVC)
        target_compile_options(ztermy_windows_protected_clipboard_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()
    add_test(NAME windows-protected-clipboard COMMAND ztermy_windows_protected_clipboard_tests)
    set_tests_properties(windows-protected-clipboard PROPERTIES RUN_SERIAL TRUE)

    qt_add_executable(ztermy_windows_sftp_file_clipboard_tests tests/windows_sftp_file_clipboard_tests.cpp)
    target_compile_features(ztermy_windows_sftp_file_clipboard_tests PRIVATE cxx_std_23)
    target_compile_definitions(ztermy_windows_sftp_file_clipboard_tests PRIVATE NOMINMAX WIN32_LEAN_AND_MEAN)
    target_link_libraries(ztermy_windows_sftp_file_clipboard_tests PRIVATE Qt6::Test ztermy_windows_clipboard)
    if(MSVC)
        target_compile_options(ztermy_windows_sftp_file_clipboard_tests PRIVATE /W4 /permissive- /utf-8 /EHsc)
    endif()
    add_test(NAME windows-sftp-file-clipboard COMMAND ztermy_windows_sftp_file_clipboard_tests)

    qt_add_executable(ztermy_terminal_item_tests
        tests/terminal_item_tests.cpp
    )

    target_compile_features(ztermy_terminal_item_tests PRIVATE cxx_std_23)
    target_link_libraries(ztermy_terminal_item_tests PRIVATE
        ztermy_terminal_ui
        Qt6::Test
    )

    if(MSVC)
        target_compile_options(ztermy_terminal_item_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME terminal-item COMMAND ztermy_terminal_item_tests)
    add_test(NAME font-typography-runtime COMMAND ztermy --font-typography-smoke
        --data-dir "${CMAKE_CURRENT_BINARY_DIR}/test-data/font-typography-runtime")
    set_tests_properties(font-typography-runtime PROPERTIES RUN_SERIAL TRUE TIMEOUT 60)
    add_test(NAME settings-reset-runtime COMMAND ztermy --settings-reset-smoke
        --data-dir "${CMAKE_CURRENT_BINARY_DIR}/test-data/settings-reset-runtime")
    set_tests_properties(settings-reset-runtime PROPERTIES RUN_SERIAL TRUE TIMEOUT 60)
    add_test(NAME terminal-sparse-runtime COMMAND ztermy --terminal-sparse-benchmark
        --data-dir "${CMAKE_CURRENT_BINARY_DIR}/test-data/terminal-sparse-runtime")
    set_tests_properties(terminal-sparse-runtime PROPERTIES RUN_SERIAL TRUE TIMEOUT 60
        ENVIRONMENT "ZTERMY_PERFORMANCE_PAINT_PHASE_DIAGNOSTIC=1")
    add_test(NAME markdown-document-runtime COMMAND ztermy --markdown-document-runtime-smoke
        --data-dir "${CMAKE_CURRENT_BINARY_DIR}/test-data/markdown-document-runtime")
    set_tests_properties(markdown-document-runtime PROPERTIES RUN_SERIAL TRUE TIMEOUT 45)
    add_test(NAME release-card-activity-runtime COMMAND ztermy --release-card-activity-smoke
        --data-dir "${CMAKE_CURRENT_BINARY_DIR}/test-data/release-card-activity-runtime")
    set_tests_properties(release-card-activity-runtime PROPERTIES RUN_SERIAL TRUE TIMEOUT 45)
    add_test(NAME tab-refresh-runtime COMMAND ztermy --tab-refresh-smoke
        --data-dir "${CMAKE_CURRENT_BINARY_DIR}/test-data/tab-refresh-runtime")
    set_tests_properties(tab-refresh-runtime PROPERTIES RUN_SERIAL TRUE TIMEOUT 60)
    add_test(NAME paste-options-runtime COMMAND ztermy --paste-options-smoke
        --data-dir "${CMAKE_CURRENT_BINARY_DIR}/test-data/paste-options-runtime")
    set_tests_properties(paste-options-runtime PROPERTIES RUN_SERIAL TRUE TIMEOUT 90)
    add_test(NAME shortcut-aliases-runtime COMMAND ztermy --shortcut-settings-smoke --shortcut-aliases-only
        --data-dir "${CMAKE_CURRENT_BINARY_DIR}/test-data/shortcut-aliases-runtime")
    set_tests_properties(shortcut-aliases-runtime PROPERTIES RUN_SERIAL TRUE TIMEOUT 45)
    add_test(NAME tab-refresh-reset-control COMMAND ztermy --tab-refresh-smoke --tab-refresh-reset-control
        --data-dir "${CMAKE_CURRENT_BINARY_DIR}/test-data/tab-refresh-reset-control")
    set_tests_properties(tab-refresh-reset-control PROPERTIES RUN_SERIAL TRUE TIMEOUT 60)

    qt_add_executable(ztermy_svg_icon_image_provider_tests
        tests/svg_icon_image_provider_tests.cpp
    )
    target_compile_features(ztermy_svg_icon_image_provider_tests PRIVATE cxx_std_23)
    target_compile_definitions(ztermy_svg_icon_image_provider_tests PRIVATE
        ZTERMY_TEST_BRANDING_DIRECTORY="${CMAKE_CURRENT_SOURCE_DIR}/resources/branding"
        ZTERMY_TEST_ICON_DIRECTORY="${CMAKE_CURRENT_SOURCE_DIR}/resources/icons"
    )
    target_link_libraries(ztermy_svg_icon_image_provider_tests PRIVATE
        ztermy_icon_rendering
        Qt6::Test
    )
    if(MSVC)
        target_compile_options(ztermy_svg_icon_image_provider_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()
    add_test(NAME svg-icon-image-provider COMMAND ztermy_svg_icon_image_provider_tests)

    qt_add_executable(ztermy_windows_executable_metadata_tests
        tests/windows_executable_metadata_tests.cpp
    )

    target_compile_features(ztermy_windows_executable_metadata_tests PRIVATE cxx_std_23)
    target_compile_definitions(ztermy_windows_executable_metadata_tests PRIVATE
        NOMINMAX
        UNICODE
        WIN32_LEAN_AND_MEAN
        _UNICODE
        ZTERMY_VERSION_MAJOR=${PROJECT_VERSION_MAJOR}
        ZTERMY_VERSION_MINOR=${PROJECT_VERSION_MINOR}
        ZTERMY_VERSION_PATCH=${PROJECT_VERSION_PATCH}
        ZTERMY_VERSION_STRING="${PROJECT_VERSION}"
    )
    target_link_libraries(ztermy_windows_executable_metadata_tests PRIVATE
        Qt6::Test
        version
    )
    add_dependencies(ztermy_windows_executable_metadata_tests ztermy)

    if(MSVC)
        target_compile_options(ztermy_windows_executable_metadata_tests PRIVATE
            /permissive-
            /utf-8
            /W4
            /Zc:__cplusplus
        )
    endif()

    add_test(NAME windows-executable-metadata COMMAND ztermy_windows_executable_metadata_tests)

    # These C++ tests do not load QML. Avoid scanning the entire repository
    # (including build trees) once per executable during Qt finalization.
    get_property(ztermy_directory_targets DIRECTORY PROPERTY BUILDSYSTEM_TARGETS)
    foreach(test_target IN LISTS ztermy_directory_targets)
        if(test_target MATCHES "^ztermy_.*_tests$")
            set_property(TARGET ${test_target} PROPERTY QT_QML_MODULE_NO_IMPORT_SCAN TRUE)
        endif()
    endforeach()

    add_test(
        NAME qml-native-window-smoke
        COMMAND ztermy
            --smoke-test
            --data-dir "${CMAKE_CURRENT_BINARY_DIR}/test-data/qml-native-window-smoke"
    )
    add_test(
        NAME title-bar-immersive-runtime
        COMMAND ztermy
            --title-bar-immersive-smoke
            --data-dir "${CMAKE_CURRENT_BINARY_DIR}/test-data/title-bar-immersive-runtime"
    )
    set_tests_properties(title-bar-immersive-runtime PROPERTIES RUN_SERIAL TRUE TIMEOUT 60)
    add_test(
        NAME title-tab-top-edge-runtime
        COMMAND ztermy
            --title-bar-immersive-smoke --title-tab-top-edge-only
            --data-dir "${CMAKE_CURRENT_BINARY_DIR}/test-data/title-tab-top-edge-runtime"
    )
    set_tests_properties(title-tab-top-edge-runtime PROPERTIES RUN_SERIAL TRUE TIMEOUT 90)
    add_test(
        NAME title-trigger-material-runtime
        COMMAND ztermy
            --title-trigger-material-smoke
            --data-dir "${CMAKE_CURRENT_BINARY_DIR}/test-data/title-trigger-material-runtime"
    )
    # 288 paired scene/desktop readbacks include inactive-window render waits.
    # This capture matrix is separate from the 60-second interaction smoke.
    set_tests_properties(title-trigger-material-runtime PROPERTIES RUN_SERIAL TRUE TIMEOUT 480)
    add_test(
        NAME retained-terminal-runtime
        COMMAND "${CMAKE_COMMAND}" -E env "ZTERMY_TEST_ENDED_COPY=1" "ZTERMY_TEST_ISOLATED_SHELLS=1"
            "$<TARGET_FILE:ztermy>" --lifecycle-runtime-smoke
            --data-dir "${CMAKE_CURRENT_BINARY_DIR}/test-data/retained-terminal-runtime"
    )
    set_tests_properties(retained-terminal-runtime PROPERTIES RUN_SERIAL TRUE TIMEOUT 60)
    add_test(
        NAME ai-long-content-runtime
        COMMAND ztermy --ai-long-content-runtime-smoke
            --data-dir "${CMAKE_CURRENT_BINARY_DIR}/test-data/ai-long-content-runtime"
    )
    # Six width/theme cases, two captures each; Debug text layout is heavier.
    set_tests_properties(ai-long-content-runtime PROPERTIES RUN_SERIAL TRUE TIMEOUT 120)
endif()

if(CMAKE_VERSION VERSION_LESS 4.3)
    message(FATAL_ERROR
        "The per-user WiX installer requires CMake 4.3 or newer. "
        "Use a current CMake release for a packaging preset."
    )
endif()

set(CPACK_GENERATOR "WIX")
    set(CPACK_WIX_VERSION "4")
    set(CPACK_PACKAGE_NAME "ztermy")
    set(CPACK_PACKAGE_VENDOR "ztermy")
    set(CPACK_PACKAGE_DESCRIPTION_SUMMARY "A native Windows 11 SSH terminal")
    set(CPACK_PACKAGE_INSTALL_DIRECTORY "ztermy")
    set(CPACK_PACKAGE_FILE_NAME
        "ztermy-${PROJECT_VERSION}-windows-x64-${ZTERMY_PACKAGE_FLAVOR}"
    )
    set(CPACK_PACKAGE_EXECUTABLES "ztermy" "ztermy")
    set(CPACK_INSTALL_CMAKE_PROJECTS
        "${CMAKE_BINARY_DIR};${PROJECT_NAME};Runtime;/"
    )
    set(CPACK_WIX_UPGRADE_GUID "5E502533-5081-4401-9549-C5403DFD123A")
    set(CPACK_WIX_ARCHITECTURE "x64")
    set(CPACK_WIX_INSTALL_SCOPE "perUser")
    set(CPACK_WIX_PROGRAM_MENU_FOLDER ".")
    set(CPACK_WIX_TEMPLATE
        "${CMAKE_CURRENT_SOURCE_DIR}/cmake/CPackWixNoLicense.template.in"
    )
    set(CPACK_WIX_SKIP_WIX_UI_EXTENSION TRUE)
    set(CPACK_WIX_ROOT_FEATURE_TITLE "ztermy")
    set(CPACK_WIX_ROOT_FEATURE_DESCRIPTION "Native SSH terminal application")
    set(CPACK_WIX_PROPERTY_ARPCOMMENTS "Windows 11 native SSH terminal")
    set(CPACK_WIX_PRODUCT_ICON "${ZTERMY_WINDOWS_ICON_PATH}")

    include(CPack)

    set(ZTERMY_WIX_DEFAULT_ROOT "$ENV{WIX}")
    if(ZTERMY_WIX_DEFAULT_ROOT STREQUAL ""
       AND EXISTS "${CMAKE_SOURCE_DIR}/build/tools/wix/wix.exe")
        set(ZTERMY_WIX_DEFAULT_ROOT "${CMAKE_SOURCE_DIR}/build/tools/wix")
    endif()
    set(
        ZTERMY_WIX_ROOT
        "${ZTERMY_WIX_DEFAULT_ROOT}"
        CACHE PATH
        "Directory containing the WiX 4 wix.exe used for installer packaging and verification"
    )
    option(
        ZTERMY_SKIP_ICE_VALIDATION
        "Skip WiX ICE validation while retaining MSI decompilation and structural contract checks"
        OFF
    )
    unset(ZTERMY_WIX_DEFAULT_ROOT)

add_custom_target(ztermy_installer
        COMMAND "${CMAKE_COMMAND}" -E env
                "WIX=${ZTERMY_WIX_ROOT}"
                "${CMAKE_CPACK_COMMAND}"
                --config "${CMAKE_BINARY_DIR}/CPackConfig.cmake"
                -G WIX
        WORKING_DIRECTORY "${CMAKE_BINARY_DIR}"
        DEPENDS ztermy
        COMMENT "Creating the per-user ztermy MSI installer"
        VERBATIM
)

if(NOT ZTERMY_STATIC_BUILD)
    add_dependencies(ztermy_installer ztermy_dynamic_deploy_smoke)
endif()

add_custom_target(ztermy_installer_contract_smoke
        COMMAND "${CMAKE_COMMAND}"
                "-DZTERMY_WIX_EXECUTABLE=${ZTERMY_WIX_ROOT}/wix.exe"
                "-DZTERMY_INSTALLER=${CMAKE_BINARY_DIR}/ztermy-${PROJECT_VERSION}-windows-x64-${ZTERMY_PACKAGE_FLAVOR}.msi"
                "-DZTERMY_INSTALLER_FLAVOR=${ZTERMY_PACKAGE_FLAVOR}"
                "-DZTERMY_INSTALLER_INSPECTION_ROOT=${CMAKE_BINARY_DIR}/test-data/installer-contract"
                "-DZTERMY_SKIP_ICE_VALIDATION:BOOL=${ZTERMY_SKIP_ICE_VALIDATION}"
                -P "${CMAKE_CURRENT_SOURCE_DIR}/cmake/VerifyWixInstaller.cmake"
        DEPENDS ztermy_installer
        COMMENT "Validating and inspecting the per-user ztermy MSI contract"
        VERBATIM
)

set(ZTERMY_RELEASE_BUNDLE_ROOT
    "${CMAKE_BINARY_DIR}/package/release/ztermy-${PROJECT_VERSION}-windows-x64-${ZTERMY_PACKAGE_FLAVOR}"
)
add_custom_target(ztermy_release_bundle
        COMMAND "${CMAKE_COMMAND}"
                "-DZTERMY_BUILD_ROOT=${CMAKE_BINARY_DIR}"
                "-DZTERMY_RELEASE_BUNDLE_ROOT=${ZTERMY_RELEASE_BUNDLE_ROOT}"
                "-DZTERMY_RELEASE_VERSION=${PROJECT_VERSION}"
                "-DZTERMY_RELEASE_FLAVOR=${ZTERMY_PACKAGE_FLAVOR}"
                "-DZTERMY_PORTABLE_ARCHIVE=${ZTERMY_PORTABLE_PACKAGE_ROOT}/ztermy-${PROJECT_VERSION}-windows-x64-${ZTERMY_PACKAGE_FLAVOR}-portable.zip"
                "-DZTERMY_INSTALLER=${CMAKE_BINARY_DIR}/ztermy-${PROJECT_VERSION}-windows-x64-${ZTERMY_PACKAGE_FLAVOR}.msi"
                -P "${CMAKE_CURRENT_SOURCE_DIR}/cmake/AssembleReleaseBundle.cmake"
        DEPENDS
            ztermy_portable_package
            ztermy_installer_contract_smoke
        COMMENT "Assembling the checksummed ztermy release bundle"
        VERBATIM
)

if(BUILD_TESTING)
    add_test(
        NAME interface-icon-assets
        COMMAND "${CMAKE_COMMAND}"
                "-DZTERMY_ICON_DIRECTORY=${CMAKE_CURRENT_SOURCE_DIR}/resources/icons"
                -P "${CMAKE_CURRENT_SOURCE_DIR}/cmake/VerifyInterfaceIcons.cmake"
    )

    add_test(
        NAME branding-assets
        COMMAND "${CMAKE_COMMAND}"
                "-DZTERMY_WINDOWS_ICON=${ZTERMY_WINDOWS_ICON_PATH}"
                "-DZTERMY_BRANDING_PNG_DIRECTORY=${ZTERMY_GENERATED_BRANDING_DIRECTORY}"
                -P "${CMAKE_CURRENT_SOURCE_DIR}/cmake/VerifyBrandingAssets.cmake"
    )

    # Keep clean-build prerequisites complete as modules add test executables.
    # A partial hand-maintained list can leave stale binaries in CTest and
    # missing Ninja module response files in the clang-tidy database.
    get_property(ZTERMY_DIRECTORY_TARGETS DIRECTORY PROPERTY BUILDSYSTEM_TARGETS)
    list(FILTER ZTERMY_DIRECTORY_TARGETS INCLUDE REGEX "^ztermy_.*_tests$")
    add_custom_target(ztermy_test_binaries DEPENDS ${ZTERMY_DIRECTORY_TARGETS})
    unset(ZTERMY_DIRECTORY_TARGETS)
endif()

find_program(ZTERMY_CLANG_FORMAT_EXECUTABLE NAMES clang-format REQUIRED)
find_program(ZTERMY_CLANG_TIDY_EXECUTABLE NAMES clang-tidy REQUIRED)

cmake_host_system_information(
    RESULT ZTERMY_PHYSICAL_CORE_COUNT
    QUERY NUMBER_OF_PHYSICAL_CORES
)
if(NOT ZTERMY_PHYSICAL_CORE_COUNT MATCHES "^[1-9][0-9]*$")
    set(ZTERMY_PHYSICAL_CORE_COUNT 2)
endif()
math(EXPR ZTERMY_CLANG_TIDY_DEFAULT_JOBS
    "(${ZTERMY_PHYSICAL_CORE_COUNT} + 1) / 2"
)
if(ZTERMY_CLANG_TIDY_DEFAULT_JOBS GREATER 4)
    set(ZTERMY_CLANG_TIDY_DEFAULT_JOBS 4)
endif()
set(
    ZTERMY_CLANG_TIDY_JOBS
    "${ZTERMY_CLANG_TIDY_DEFAULT_JOBS}"
    CACHE STRING
    "Maximum concurrent clang-tidy translation units"
)
if(NOT ZTERMY_CLANG_TIDY_JOBS MATCHES "^[1-9][0-9]*$")
    message(FATAL_ERROR
        "ZTERMY_CLANG_TIDY_JOBS must be a positive integer; found: "
        "${ZTERMY_CLANG_TIDY_JOBS}"
    )
endif()
set_property(GLOBAL APPEND PROPERTY JOB_POOLS
    "ztermy_clang_tidy_pool=${ZTERMY_CLANG_TIDY_JOBS}"
)

execute_process(
    COMMAND "${ZTERMY_CLANG_FORMAT_EXECUTABLE}" --version
    RESULT_VARIABLE ZTERMY_CLANG_FORMAT_VERSION_RESULT
    OUTPUT_VARIABLE ZTERMY_CLANG_FORMAT_VERSION_OUTPUT
    ERROR_VARIABLE ZTERMY_CLANG_FORMAT_VERSION_OUTPUT
    OUTPUT_STRIP_TRAILING_WHITESPACE
)
if(NOT ZTERMY_CLANG_FORMAT_VERSION_RESULT EQUAL 0
   OR NOT ZTERMY_CLANG_FORMAT_VERSION_OUTPUT MATCHES "version ([0-9]+\\.[0-9]+(\\.[0-9]+)?)"
   OR CMAKE_MATCH_1 VERSION_LESS "22.1")
    message(FATAL_ERROR
        "ztermy requires clang-format 22.1 or newer for its formatting gate; "
        "found: ${ZTERMY_CLANG_FORMAT_VERSION_OUTPUT}"
    )
endif()

execute_process(
    COMMAND "${ZTERMY_CLANG_TIDY_EXECUTABLE}" --version
    RESULT_VARIABLE ZTERMY_CLANG_TIDY_VERSION_RESULT
    OUTPUT_VARIABLE ZTERMY_CLANG_TIDY_VERSION_OUTPUT
    ERROR_VARIABLE ZTERMY_CLANG_TIDY_VERSION_OUTPUT
    OUTPUT_STRIP_TRAILING_WHITESPACE
)
if(NOT ZTERMY_CLANG_TIDY_VERSION_RESULT EQUAL 0
   OR NOT ZTERMY_CLANG_TIDY_VERSION_OUTPUT MATCHES "version ([0-9]+\\.[0-9]+(\\.[0-9]+)?)"
   OR CMAKE_MATCH_1 VERSION_LESS "22.1")
    message(FATAL_ERROR
        "ztermy requires clang-tidy 22.1 or newer for its static-analysis gate; "
        "found: ${ZTERMY_CLANG_TIDY_VERSION_OUTPUT}"
    )
endif()

file(GLOB_RECURSE ZTERMY_FORMAT_SOURCES
    CONFIGURE_DEPENDS
    LIST_DIRECTORIES FALSE
    "${CMAKE_CURRENT_SOURCE_DIR}/src/*.cpp"
    "${CMAKE_CURRENT_SOURCE_DIR}/src/*.h"
    "${CMAKE_CURRENT_SOURCE_DIR}/tests/*.cpp"
    "${CMAKE_CURRENT_SOURCE_DIR}/tests/*.h"
    "${CMAKE_CURRENT_SOURCE_DIR}/tools/*.cpp"
    "${CMAKE_CURRENT_SOURCE_DIR}/tools/*.h"
)
file(GLOB_RECURSE ZTERMY_TIDY_SOURCES
    CONFIGURE_DEPENDS
    LIST_DIRECTORIES FALSE
    "${CMAKE_CURRENT_SOURCE_DIR}/src/*.cpp"
)
if(BUILD_TESTING)
    file(GLOB_RECURSE ZTERMY_TIDY_TEST_SOURCES
        CONFIGURE_DEPENDS
        LIST_DIRECTORIES FALSE
        "${CMAKE_CURRENT_SOURCE_DIR}/tests/*.cpp"
    )
    list(APPEND ZTERMY_TIDY_SOURCES ${ZTERMY_TIDY_TEST_SOURCES})
endif()
file(GLOB_RECURSE ZTERMY_TIDY_TOOL_SOURCES
    CONFIGURE_DEPENDS
    LIST_DIRECTORIES FALSE
    "${CMAKE_CURRENT_SOURCE_DIR}/tools/*.cpp"
)
list(APPEND ZTERMY_TIDY_SOURCES ${ZTERMY_TIDY_TOOL_SOURCES})
list(SORT ZTERMY_FORMAT_SOURCES)
list(SORT ZTERMY_TIDY_SOURCES)

# Keep the complete file set without exceeding Windows' command-line limit.
# Ninja wraps long custom commands in CMD, whose limit is smaller than CreateProcess.
set(ZTERMY_FORMAT_RESPONSE_CONTENT "--dry-run\n--Werror\n")
foreach(format_source IN LISTS ZTERMY_FORMAT_SOURCES)
    string(APPEND ZTERMY_FORMAT_RESPONSE_CONTENT "\"${format_source}\"\n")
endforeach()
file(GENERATE
    OUTPUT "${CMAKE_CURRENT_BINARY_DIR}/format-check.rsp"
    CONTENT "${ZTERMY_FORMAT_RESPONSE_CONTENT}"
)
unset(ZTERMY_FORMAT_RESPONSE_CONTENT)
unset(format_source)

add_custom_target(ztermy_format_check
    COMMAND "${ZTERMY_CLANG_FORMAT_EXECUTABLE}"
            "@${CMAKE_CURRENT_BINARY_DIR}/format-check.rsp"
    COMMENT "Checking C++ formatting"
    USES_TERMINAL
    VERBATIM
)

add_custom_target(ztermy_clang_tidy_prerequisites)
add_dependencies(ztermy_clang_tidy_prerequisites ztermy)
add_dependencies(ztermy_clang_tidy_prerequisites
    ztermy_performance_launcher ztermy_performance_report)
if(TARGET ztermy_terminal_image_memory_probe)
    # EXCLUDE_FROM_ALL probes still appear in the analysis compilation database.
    # Generate their Ninja module response files before clang-tidy reads it.
    add_dependencies(ztermy_clang_tidy_prerequisites ztermy_terminal_image_memory_probe)
endif()
if(TARGET ztermy_leak_detector_probe)
    add_dependencies(ztermy_clang_tidy_prerequisites ztermy_leak_detector_probe ztermy_qt_heap_lifetime_probe)
endif()
if(BUILD_TESTING)
    add_dependencies(ztermy_clang_tidy_prerequisites ztermy_test_binaries)
endif()

set(ZTERMY_CLANG_TIDY_TARGETS)
set(ZTERMY_CLANG_TIDY_INDEX 0)
foreach(tidy_source IN LISTS ZTERMY_TIDY_SOURCES)
    math(EXPR ZTERMY_CLANG_TIDY_INDEX "${ZTERMY_CLANG_TIDY_INDEX} + 1")
    set(tidy_target "ztermy_clang_tidy_tu_${ZTERMY_CLANG_TIDY_INDEX}")
    file(RELATIVE_PATH tidy_source_display
        "${CMAKE_CURRENT_SOURCE_DIR}"
        "${tidy_source}"
    )
    add_custom_target(${tidy_target}
        COMMAND "${ZTERMY_CLANG_TIDY_EXECUTABLE}"
                -p "${CMAKE_BINARY_DIR}"
                --warnings-as-errors=*
                --quiet
                "${tidy_source}"
        COMMENT "clang-tidy ${tidy_source_display}"
        JOB_POOL ztermy_clang_tidy_pool
        VERBATIM
    )
    add_dependencies(${tidy_target} ztermy_clang_tidy_prerequisites)
    list(APPEND ZTERMY_CLANG_TIDY_TARGETS ${tidy_target})
endforeach()

add_custom_target(ztermy_clang_tidy_check
    DEPENDS ${ZTERMY_CLANG_TIDY_TARGETS}
)

# A distributable static bundle must never be assembled from a source tree
# that only passed the dynamic Debug compilation database. MSVC's Release
# iterator and preprocessor configuration can expose diagnostics that are not
# actionable in Debug, so make the package target enforce its own analysis.
if(TARGET ztermy_release_bundle)
    add_dependencies(ztermy_release_bundle ztermy_clang_tidy_check ztermy_code_structure_gate)
endif()

unset(ZTERMY_CLANG_TIDY_DEFAULT_JOBS)
unset(ZTERMY_CLANG_TIDY_INDEX)
unset(ZTERMY_CLANG_TIDY_TARGETS)
unset(ZTERMY_PHYSICAL_CORE_COUNT)

if(NOT TARGET Qt6::qmlformat)
    message(FATAL_ERROR "Qt6::qmlformat is required for the QML formatting gate")
endif()

set(ZTERMY_QML_FORMAT_WORK_ROOT
    "${CMAKE_CURRENT_BINARY_DIR}/test-data/qml-format-check"
)
add_custom_target(ztermy_qml_format_check
    COMMAND "${CMAKE_COMMAND}" -E rm -rf
            "${ZTERMY_QML_FORMAT_WORK_ROOT}"
    COMMAND "${CMAKE_COMMAND}"
            "-DZTERMY_QMLFORMAT_EXECUTABLE=$<TARGET_FILE:Qt6::qmlformat>"
            "-DZTERMY_QML_SOURCE_ROOT=${CMAKE_CURRENT_SOURCE_DIR}/src/ui/qml"
            "-DZTERMY_QML_FORMAT_WORK_ROOT=${ZTERMY_QML_FORMAT_WORK_ROOT}"
            -P "${CMAKE_CURRENT_SOURCE_DIR}/cmake/CheckQmlFormat.cmake"
    COMMENT "Checking QML formatting with Qt qmlformat"
    USES_TERMINAL
    VERBATIM
)

add_custom_target(ztermy_qml_quality_check
    DEPENDS
        ztermy_qml_format_check
        ztermy_qmllint
)

if(BUILD_TESTING)
    set(ZTERMY_V1_PREFLIGHT_PREREQUISITES
        ztermy_test_binaries
        ztermy_qml_quality_check
    )

    if(ZTERMY_STATIC_BUILD)
        list(APPEND ZTERMY_V1_PREFLIGHT_PREREQUISITES
            ztermy_release_bundle
        )
    endif()

    add_custom_target(ztermy_v1_preflight_prerequisites
        DEPENDS ${ZTERMY_V1_PREFLIGHT_PREREQUISITES}
    )

    set(ZTERMY_V1_PREFLIGHT_DATA_ROOT
        "${CMAKE_CURRENT_BINARY_DIR}/test-data/v1-runtime-preflight"
    )
    add_custom_target(ztermy_v1_runtime_preflight
        COMMAND "${CMAKE_COMMAND}" -E rm -rf
                "${ZTERMY_V1_PREFLIGHT_DATA_ROOT}"
        COMMAND "$<TARGET_FILE:ztermy>"
                --window-runtime-smoke
                --data-dir "${ZTERMY_V1_PREFLIGHT_DATA_ROOT}/window-work-area"
        COMMAND "$<TARGET_FILE:ztermy>"
                --window-appearance-smoke
                --data-dir "${ZTERMY_V1_PREFLIGHT_DATA_ROOT}/window-appearance"
        COMMAND "$<TARGET_FILE:ztermy>"
                --window-resize-smoke
                --data-dir "${ZTERMY_V1_PREFLIGHT_DATA_ROOT}/window-resize"
        COMMAND "${CMAKE_COMMAND}"
                "-DZTERMY_DPI_SMOKE_EXECUTABLE=$<TARGET_FILE:ztermy>"
                "-DZTERMY_DPI_SMOKE_DATA_ROOT=${ZTERMY_V1_PREFLIGHT_DATA_ROOT}/window-dpi"
                -P "${CMAKE_CURRENT_SOURCE_DIR}/cmake/RunWindowDpiSmoke.cmake"
        COMMAND "$<TARGET_FILE:ztermy>"
                --ui-layout-smoke
                --data-dir "${ZTERMY_V1_PREFLIGHT_DATA_ROOT}/ui-layout"
        COMMAND "$<TARGET_FILE:ztermy>"
                --ui-keyboard-smoke
                --data-dir "${ZTERMY_V1_PREFLIGHT_DATA_ROOT}/ui-keyboard"
        COMMAND "$<TARGET_FILE:ztermy>"
                --terminal-render-smoke
                --data-dir "${ZTERMY_V1_PREFLIGHT_DATA_ROOT}/terminal-render"
        COMMAND "$<TARGET_FILE:ztermy>"
                --lifecycle-runtime-smoke
                --data-dir "${ZTERMY_V1_PREFLIGHT_DATA_ROOT}/lifecycle"
        DEPENDS
            ztermy_v1_preflight_prerequisites
            ztermy_clang_tidy_check
        COMMENT "Running all eight real-window gates serially"
        USES_TERMINAL
        VERBATIM
    )

    add_custom_target(ztermy_v1_automated_preflight
        COMMAND "${CMAKE_CTEST_COMMAND}"
                --test-dir "${CMAKE_BINARY_DIR}"
                -E "^ssh-real-host$"
                --output-on-failure
        DEPENDS
            ztermy_format_check
            ztermy_clang_tidy_check
            ztermy_code_structure_gate
            ztermy_v1_runtime_preflight
        COMMENT "Running the complete automated V1 preflight"
        USES_TERMINAL
        VERBATIM
    )

    # Keep the V1 target as a compatible spelling for existing developer
    # workflows while exposing the product milestone used by current release
    # documentation. The preflight is safe by construction: real-host tests
    # remain explicit, separately authorized checks.
    add_custom_target(ztermy_v2_automated_preflight
        DEPENDS ztermy_v1_automated_preflight
    )

    set(ZTERMY_V2_14_STABILITY_DATA_ROOT
        "${CMAKE_CURRENT_BINARY_DIR}/test-data/v2-14-stability"
    )
    add_custom_target(ztermy_v2_14_stability_core
        COMMAND "${CMAKE_COMMAND}" -E rm -rf
                "${ZTERMY_V2_14_STABILITY_DATA_ROOT}"
        COMMAND "${CMAKE_COMMAND}" -E env
                "ZTERMY_RUN_LOCAL_SOAK_GATE=1"
                "ZTERMY_LOCAL_SOAK_SECONDS=30"
                "$<TARGET_FILE:ztermy_local_terminal_session_tests>"
                survivesSustainedInteractionWithoutLatencyGrowth
        COMMAND "${CMAKE_CTEST_COMMAND}"
                --test-dir "${CMAKE_BINARY_DIR}"
                -R "^(last-known-good-file|application-settings|ssh-profile-store|port-forwarding-rule-store|script-store|workspace-state-store|credential-vault|session-log-writer|sftp-session|transfer-manager|transfer-recovery-store|transfer-batch-recovery-store|port-forwarding-job|ssh-runtime|app-controller|diagnostic-reporter)$"
                --output-on-failure
        DEPENDS ztermy_test_binaries
        COMMENT "Running the bounded V2.14 persistence and lifecycle stability core"
        USES_TERMINAL
        VERBATIM
    )

    add_custom_target(ztermy_v2_14_stability_preflight
        DEPENDS
            ztermy_v2_14_stability_core
            ztermy_v1_runtime_preflight
        COMMENT "Running the complete V2.14 stability and Windows runtime preflight"
    )

    unset(ZTERMY_V1_PREFLIGHT_DATA_ROOT)
    unset(ZTERMY_V1_PREFLIGHT_PREREQUISITES)
    unset(ZTERMY_V2_14_STABILITY_DATA_ROOT)
endif()

unset(ZTERMY_FORMAT_SOURCES)
if(BUILD_TESTING)
    # Append rather than replacing per-test Qt/environment settings.
    get_property(ZTERMY_ISOLATED_TESTS DIRECTORY PROPERTY TESTS)
    set_property(TEST ${ZTERMY_ISOLATED_TESTS} APPEND PROPERTY
        ENVIRONMENT "ZTERMY_TEST_ISOLATED_SHELLS=1")
    unset(ZTERMY_ISOLATED_TESTS)
endif()
unset(ZTERMY_TIDY_SOURCES)
unset(ZTERMY_TIDY_TEST_SOURCES)
unset(ZTERMY_TIDY_TOOL_SOURCES)
unset(ZTERMY_QML_FORMAT_WORK_ROOT)
unset(ZTERMY_RELEASE_BUNDLE_ROOT)
unset(ZTERMY_CLANG_FORMAT_VERSION_OUTPUT)
unset(ZTERMY_CLANG_FORMAT_VERSION_RESULT)
unset(ZTERMY_CLANG_TIDY_VERSION_OUTPUT)
unset(ZTERMY_CLANG_TIDY_VERSION_RESULT)
