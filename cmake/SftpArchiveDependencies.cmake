include(FetchContent)

function(ztermy_add_archive_reader_dependencies)
    set(CMAKE_POLICY_DEFAULT_CMP0077 NEW)
    set(CMAKE_POLICY_DEFAULT_CMP0126 NEW)
    set(CMAKE_EXPORT_NO_PACKAGE_REGISTRY ON)

    set(ZLIB_BUILD_SHARED OFF)
    set(ZLIB_BUILD_STATIC ON)
    set(ZLIB_BUILD_TESTING OFF)
    set(ZLIB_INSTALL OFF)
    FetchContent_Declare(
        ZLIB
        URL https://zlib.net/zlib-1.4.tar.gz
        URL_HASH SHA256=02dd159783677a749c04adbdd02b55b8a2bcc7e054f51b76b549199a916ad584
        DOWNLOAD_EXTRACT_TIMESTAMP TRUE
        SYSTEM
        EXCLUDE_FROM_ALL
        OVERRIDE_FIND_PACKAGE
    )
    FetchContent_MakeAvailable(ZLIB)
    # Libarchive's FindZLIB discovery needs legacy variables in addition to
    # the target. Redirect only to the exact static zlib already built here.
    file(WRITE "${CMAKE_FIND_PACKAGE_REDIRECTS_DIR}/zlib-extra.cmake"
        "set(ZLIB_FOUND TRUE)\n"
        "set(ZLIB_INCLUDE_DIR \"\${zlib_SOURCE_DIR};\${zlib_BINARY_DIR}\")\n"
        "set(ZLIB_LIBRARIES ZLIB::ZLIBSTATIC)\n")
    file(WRITE "${CMAKE_FIND_PACKAGE_REDIRECTS_DIR}/zlib-config-version.cmake"
        "set(PACKAGE_VERSION 1.4)\n"
        "set(PACKAGE_VERSION_COMPATIBLE TRUE)\n")
    # Static zlib's calling convention is already known, so no configure-time
    # link probe against an as-yet unbuilt target is needed.
    set(ZLIB_WINAPI FALSE)
    set(ZLIB_DLL FALSE)
    set(WITHOUT_ZLIB_DLL TRUE)
    set(BUILD_SHARED_LIBS OFF)
    set(MSVC_USE_STATIC_CRT OFF)
    set(POSIX_REGEX_LIB NONE)
    foreach(feature IN ITEMS
            ENABLE_MBEDTLS ENABLE_NETTLE ENABLE_OPENSSL ENABLE_LIBB2
            ENABLE_LZ4 ENABLE_LZO ENABLE_LZMA ENABLE_ZSTD ENABLE_BZip2
            ENABLE_LIBXML2 ENABLE_BSDXML ENABLE_EXPAT ENABLE_WIN32_XMLLITE
            ENABLE_PCREPOSIX ENABLE_PCRE2POSIX ENABLE_LIBGCC ENABLE_CNG
            ENABLE_TAR ENABLE_CPIO ENABLE_CAT ENABLE_UNZIP ENABLE_XATTR
            ENABLE_ACL ENABLE_TEST ENABLE_INSTALL)
        set(${feature} OFF)
    endforeach()
    FetchContent_Declare(
        libarchive
        URL https://github.com/libarchive/libarchive/releases/download/v3.8.11/libarchive-3.8.11.tar.gz
        URL_HASH SHA256=900fe9fc7237c2b04f090f3c3648de8fe597525771f5035016537ce2d667d12b
        DOWNLOAD_EXTRACT_TIMESTAMP TRUE
        SYSTEM
        EXCLUDE_FROM_ALL
    )
    FetchContent_MakeAvailable(libarchive)

    # Both Windows distributions embed the upstream notices in the application.
    # COPYING identifies exceptions; retain the per-file copyright blocks too.
    file(READ "${libarchive_SOURCE_DIR}/COPYING" libarchive_license)
    file(READ "${zlib_SOURCE_DIR}/LICENSE" zlib_license)
    set(notices "libarchive 3.8.11\nhttps://github.com/libarchive/libarchive\n\n${libarchive_license}\n")
    file(GLOB archive_sources "${libarchive_SOURCE_DIR}/libarchive/*.c" "${libarchive_SOURCE_DIR}/libarchive/*.h")
    foreach(source IN LISTS archive_sources)
        file(READ "${source}" header LIMIT 16384)
        while(TRUE)
            string(REGEX MATCH "^[ \t\r\n]*/\\*([^*]|\\*+[^*/])*\\*+/" leading_comment "${header}")
            if(leading_comment STREQUAL "")
                break()
            endif()
            string(LENGTH "${leading_comment}" comment_size)
            string(SUBSTRING "${header}" ${comment_size} -1 header)
            string(STRIP "${leading_comment}" leading_comment)
            if(leading_comment MATCHES "[Cc]opyright")
                string(SHA256 block_hash "${leading_comment}")
                if(NOT DEFINED notice_seen_${block_hash})
                    set(notice_seen_${block_hash} TRUE)
                    get_filename_component(name "${source}" NAME)
                    string(APPEND notices "\nlibarchive/${name}\n${leading_comment}\n")
                endif()
            endif()
        endwhile()
    endforeach()
    string(APPEND notices "\nzlib 1.4\nhttps://zlib.net/\n\n${zlib_license}\n")
    set(notice_file "${CMAKE_CURRENT_BINARY_DIR}/generated/Sftp-Archive-NOTICES.txt")
    file(CONFIGURE OUTPUT "${notice_file}" CONTENT "@notices@" @ONLY)
    set(ZTERMY_SFTP_ARCHIVE_NOTICE "${notice_file}" PARENT_SCOPE)
endfunction()
