#!/usr/bin/env bash
# Checks the signed Android release build and copies it into a folder under the names it
# has in a GitHub release. Used by ci.yml after ./gradlew assembleRelease bundleRelease.
#
# Usage: package-android.sh <output-dir>
# Environment: NUT_VERSION (the version the app must have), ANDROID_HOME
set -euo pipefail

[[ $# -eq 1 ]] || { echo "package-android: usage: package-android.sh <output-dir>" >&2; exit 2; }
: "${NUT_VERSION:?}" "${ANDROID_HOME:?}"
out="$1"
build="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)/android/app/build/outputs"
apk="${build}/apk/release/app-release.apk"
aab="${build}/bundle/release/app-release.aab"
name="folder-sync-for-nextcloud-${NUT_VERSION}"

fail() {
  echo "::error title=Android app::$*"
  exit 1
}

tools="$(find "${ANDROID_HOME}/build-tools" -mindepth 1 -maxdepth 1 -type d | sort -V | tail -1)"
[[ -f "${apk}" ]] || fail "There is no signed APK."
[[ -f "${aab}" ]] || fail "There is no app bundle."

package="$("${tools}/aapt2" dump badging "${apk}" | grep '^package:')"
[[ "${package}" == *" versionName='${NUT_VERSION}' "* ]] ||
  fail "The APK does not have version ${NUT_VERSION}: ${package}"
certificate="$("${tools}/apksigner" verify --print-certs "${apk}" | grep -m1 'SHA-256')" ||
  fail "The APK is not signed."
[[ "$(unzip -l "${aab}")" == *META-INF/*.RSA* ]] || fail "The app bundle is not signed."

mkdir -p "${out}"
cp "${apk}" "${out}/${name}.apk"
cp "${aab}" "${out}/${name}.aab"
# F-Droid learns from this file that there is a new version.
code="$(sed -E "s/.* versionCode='([0-9]+)'.*/\1/" <<<"${package}")"
printf '{"versionName":"%s","versionCode":%s}\n' "${NUT_VERSION}" "${code}" > "${out}/android-version.json"

# What others need to build the same APK, and to check that it is the usual key.
{
  echo "### Android app ${NUT_VERSION} (version code ${code})"
  echo
  echo "- ${certificate}"
  echo "- $(rustc --version)"
  echo "- $(cargo ndk --version 2>&1 | head -1)"
  echo "- $(java -version 2>&1 | head -1)"
} | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
