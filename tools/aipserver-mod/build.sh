#!/usr/bin/env bash
# Build tools/aipserver-mod (JDK 21 container, Gradle cache in the volume forgeaip-gradle) when the jar is missing or older than its sources.
# Prints the jar's path. Needs the network on the first build (Fabric Loom, Minecraft, mappings), then the cache.
set -euo pipefail
dir=$(cd "$(dirname "$0")" && pwd)
jar=$dir/build/libs/aipserver-1.0.0.jar
JDK=eclipse-temurin:21-jdk
if [ ! -f "$jar" ] || [ -n "$(find "$dir/src" "$dir/build.gradle" "$dir/gradle.properties" -newer "$jar" 2>/dev/null)" ]; then
  docker run --rm --memory 3g -u 0 -v forgeaip-gradle:/root/.gradle -v "$dir":/src -w /src "$JDK" ./gradlew --no-daemon -q build >&2
  docker run --rm -u 0 -v "$dir":/src busybox chown -R 0:0 /src/build /src/.gradle >/dev/null 2>&1 || true
fi
echo "$jar"
