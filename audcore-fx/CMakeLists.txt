cmake_minimum_required(VERSION 3.22)
project(NowSubAudcoreFX VERSION 0.1.8 LANGUAGES CXX)
set(NOWSUB_VST3_VERSION 0.1.7)

set(AUD_IO "${CMAKE_CURRENT_SOURCE_DIR}/../inputs/aud-io/vendor")
add_library(NowSubSource STATIC Source.cpp "${AUD_IO}/aud_io.cpp")
target_include_directories(NowSubSource PUBLIC "${AUD_IO}")
target_compile_features(NowSubSource PUBLIC cxx_std_20)
target_compile_definitions(NowSubSource PUBLIC AUD_IO_STATIC)
target_link_libraries(NowSubSource PUBLIC version bcrypt advapi32 shell32 ole32)
set_target_properties(NowSubSource PROPERTIES MSVC_RUNTIME_LIBRARY "MultiThreaded")

add_library(NowSubFx SHARED Rack.cpp)
target_compile_definitions(NowSubFx PRIVATE AUDCORE_FX_EXPORTS AUDCORE_FX_RACK_ONLY NOWSUB_VERSION="${PROJECT_VERSION}")
target_link_libraries(NowSubFx PRIVATE NowSubSource)
set_target_properties(NowSubFx PROPERTIES MSVC_RUNTIME_LIBRARY "MultiThreaded" OUTPUT_NAME "NowSub-v${PROJECT_VERSION}" SUFFIX ".fx.audcore")
if(MSVC)
  target_compile_options(NowSubSource PRIVATE /utf-8 /W4)
  target_compile_options(NowSubFx PRIVATE /utf-8 /W4)
endif()

set(NOWSUB_VST3_FRAMEWORK "" CACHE PATH "Directory containing Interfaces.cpp and sdk/pluginterfaces")
if(NOWSUB_VST3_FRAMEWORK)
  add_library(NowSubVst3 MODULE Vst3.cpp
    "${NOWSUB_VST3_FRAMEWORK}/Interfaces.cpp"
    "${NOWSUB_VST3_FRAMEWORK}/sdk/pluginterfaces/base/funknown.cpp"
    "${NOWSUB_VST3_FRAMEWORK}/sdk/pluginterfaces/base/coreiids.cpp")
  target_include_directories(NowSubVst3 PRIVATE "${NOWSUB_VST3_FRAMEWORK}/sdk")
  target_compile_definitions(NowSubVst3 PRIVATE NOWSUB_VERSION="${NOWSUB_VST3_VERSION}")
  target_link_libraries(NowSubVst3 PRIVATE NowSubSource)
  set_target_properties(NowSubVst3 PROPERTIES MSVC_RUNTIME_LIBRARY "MultiThreaded"
    PREFIX "" OUTPUT_NAME "NowSub-v${NOWSUB_VST3_VERSION}" ARCHIVE_OUTPUT_NAME "NowSubVst3" SUFFIX ".vst3")
  if(MSVC)
    target_compile_options(NowSubVst3 PRIVATE /utf-8 /W4)
  endif()
endif()
