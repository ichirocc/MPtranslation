cmake_minimum_required(VERSION 3.22)
project(magi_core LANGUAGES C CXX)


set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)


set(GGML_NATIVE OFF CACHE BOOL "" FORCE)
set(GGML_OPENMP OFF CACHE BOOL "" FORCE)
set(GGML_AVX2 ON CACHE BOOL "" FORCE)
set(GGML_FMA ON CACHE BOOL "" FORCE)
set(GGML_F16C ON CACHE BOOL "" FORCE)
set(GGML_AVX512 OFF CACHE BOOL "" FORCE)
set(GGML_AVX512_VBMI OFF CACHE BOOL "" FORCE)
set(GGML_AVX512_VNNI OFF CACHE BOOL "" FORCE)
set(GGML_CUDA OFF CACHE BOOL "" FORCE)
set(GGML_VULKAN OFF CACHE BOOL "" FORCE)
set(BUILD_SHARED_LIBS OFF CACHE BOOL "" FORCE)
set(LLAMA_BUILD_TESTS OFF CACHE BOOL "" FORCE)
set(LLAMA_BUILD_EXAMPLES OFF CACHE BOOL "" FORCE)
set(LLAMA_CURL OFF CACHE BOOL "" FORCE)


add_subdirectory(third_party/llama.cpp EXCLUDE_FROM_ALL)


set(ORT_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/third_party/onnxruntime")
find_library(ORT_LIB NAMES onnxruntime PATHS "${ORT_ROOT}/lib" REQUIRED)


add_library(magi_core SHARED
    core/src/magi_translator.cpp
)


target_compile_definitions(magi_core PRIVATE MAGI_CORE_EXPORTS NOMINMAX WIN32_LEAN_AND_MEAN)
target_include_directories(magi_core PUBLIC
    "${CMAKE_CURRENT_SOURCE_DIR}/core/include"
    "${CMAKE_CURRENT_SOURCE_DIR}/core/src"
    "${CMAKE_CURRENT_SOURCE_DIR}/third_party/miniaudio"
    "${ORT_ROOT}/include"
)
target_link_libraries(magi_core PRIVATE llama ggml "${ORT_LIB}" ole32 uuid winmm)


if(MSVC)
    target_compile_options(magi_core PRIVATE /O2 /arch:AVX2 /utf-8 /W3)
endif()


add_custom_command(TARGET magi_core POST_BUILD
    COMMAND ${CMAKE_COMMAND} -E copy_if_different
        "${ORT_ROOT}/lib/onnxruntime.dll"
        "$<TARGET_FILE_DIR:magi_core>"
)