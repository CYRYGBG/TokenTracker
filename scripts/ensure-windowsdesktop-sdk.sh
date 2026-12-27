#!/bin/zsh
# macOS cross-build helper (fork): publish the Windows app from a Mac.
#
# Homebrew's dotnet@8 is a source build and ships without
# Sdks/Microsoft.NET.Sdk.WindowsDesktop, which
# `dotnet publish -r win-x64 -p:EnableWindowsTargeting=true` needs
# (otherwise: "error MSB4019: The imported project ... Microsoft.NET.Sdk.WindowsDesktop.targets
# was not found"). Take that one folder from the official SDK of the SAME version,
# keep it outside /tmp, and link it into the SDK.
#
#   HTTP_PROXY=http://127.0.0.1:7897 HTTPS_PROXY=http://127.0.0.1:7897 \
#     zsh scripts/ensure-windowsdesktop-sdk.sh
#
# Optional: TOKENTRACKER_DOTNET_SDK_TARBALL=<path> reuses an already downloaded
# official SDK tarball (its SHA-512 is still checked against the release metadata).
#
# The copy must not live in /tmp: macOS cleans files there that have not been
# read for a few days, and a vanished build input is exactly how the 2026-12-27
# outage happened (see docs/fork/STATUS.md). This script only ever adds the one
# missing link and touches nothing else inside the SDK.
set -euo pipefail

NAME=Microsoft.NET.Sdk.WindowsDesktop
export DOTNET_CLI_UI_LANGUAGE=en DOTNET_NOLOGO=1
VERSION=$(dotnet --version)
# "Base Path" in `dotnet --info` is the SDK folder: <dotnet root>/sdk/<version>/
SDKS=$(dotnet --info | awk '/^ *Base Path:/{v=$0; sub(/^ *Base Path: */, "", v); print v}' | tail -n 1)
if [ -z "$SDKS" ] || [ ! -d "${SDKS%/}/Sdks" ]; then
  echo "could not locate the Sdks folder of dotnet $VERSION (dotnet --info gave '$SDKS')" >&2
  exit 1
fi
SDKS="${SDKS%/}/Sdks"
TARGET="$SDKS/$NAME"
REL="targets/$NAME.targets"

if [ -f "$TARGET/$REL" ]; then
  echo "$NAME $VERSION already present: $(cd "$TARGET" && pwd -P)"
  exit 0
fi
if [ -e "$TARGET" ]; then
  echo "$TARGET exists but has no $REL; not touching it" >&2
  exit 1
fi
if [ ! -w "$SDKS" ]; then
  echo "$SDKS is not writable" >&2
  exit 1
fi

CACHE="${XDG_CACHE_HOME:-$HOME/.cache}/tokentracker-build/dotnet-sdk-$VERSION"
if [ ! -f "$CACHE/$NAME/$REL" ]; then
  # RID names: osx-arm64 / osx-x64. The archive on disk is named by version
  # (dotnet-sdk-8.0.132-osx-arm64.tar.gz); the metadata names the same file
  # by RID (dotnet-sdk-osx-arm64.tar.gz).
  ARCH=$(uname -m)
  if [ "$ARCH" = "x86_64" ]; then ARCH=x64; fi
  RID="osx-$ARCH"
  META_NAME="dotnet-sdk-$RID.tar.gz"
  TARBALL_NAME="dotnet-sdk-$VERSION-$RID.tar.gz"
  BASE_URL="https://builds.dotnet.microsoft.com/dotnet"
  WORK=$(mktemp -d "${TMPDIR:-/tmp}/tt-dotnet-sdk.XXXXXX")
  trap 'rm -rf "$WORK"' EXIT
  mkdir -p "$WORK/meta" "$WORK/archive" "$WORK/extract"

  # Metadata first (small), so a lookup problem fails before the big download.
  curl -fsSL --retry 3 --connect-timeout 20 -o "$WORK/meta/releases.json" \
    "$BASE_URL/release-metadata/${VERSION%.*}/releases.json"
  # release-metadata/8.0/releases.json: releases[].sdks[].files[] = { name, rid, url, hash (SHA-512) }
  EXPECTED=$(node -e '
    const [meta, version, rid, metaName, file] = process.argv.slice(1).map((a, i) => (i === 0 ? JSON.parse(require("fs").readFileSync(a, "utf8")) : a));
    const sdk = meta.releases.flatMap((r) => r.sdks || []).find((s) => s.version === version);
    const entry = sdk && (sdk.files || []).find((f) => f.rid === rid && f.name === metaName && String(f.url || "").endsWith("/" + file));
    if (!entry || !/^[0-9a-f]{128}$/.test(entry.hash)) { console.error(`no SHA-512 for ${file} ${version} in release metadata`); process.exit(1); }
    console.log(entry.hash);
  ' "$WORK/meta/releases.json" "$VERSION" "$RID" "$META_NAME" "$TARBALL_NAME")
  if [ -n "${TOKENTRACKER_DOTNET_SDK_TARBALL:-}" ]; then
    cp "$TOKENTRACKER_DOTNET_SDK_TARBALL" "$WORK/archive/$TARBALL_NAME"
  else
    curl -fsSL --retry 3 --connect-timeout 20 -o "$WORK/archive/$TARBALL_NAME" \
      "$BASE_URL/Sdk/$VERSION/$TARBALL_NAME"
  fi
  ACTUAL=$(openssl dgst -sha512 -hex < "$WORK/archive/$TARBALL_NAME" | awk '{print $NF}')
  if [ "$EXPECTED" != "$ACTUAL" ]; then
    echo "SHA-512 mismatch for $TARBALL_NAME (expected $EXPECTED, got $ACTUAL)" >&2
    exit 1
  fi
  echo "$TARBALL_NAME sha512 verified"

  # Only the one folder leaves the archive. Member names carry a "./" prefix.
  tar -xzf "$WORK/archive/$TARBALL_NAME" -C "$WORK/extract" \
    "./sdk/$VERSION/Sdks/$NAME"
  EXTRACTED="$WORK/extract/sdk/$VERSION/Sdks/$NAME"
  if [ ! -f "$EXTRACTED/$REL" ]; then
    echo "$TARBALL_NAME does not contain sdk/$VERSION/Sdks/$NAME/$REL" >&2
    exit 1
  fi
  mkdir -p "$CACHE"
  rm -rf "$CACHE/$NAME"
  mv "$EXTRACTED" "$CACHE/$NAME"
  echo "$NAME $VERSION -> $CACHE/$NAME"
fi

ln -sfn "$CACHE/$NAME" "$TARGET"
echo "linked $TARGET -> $CACHE/$NAME"
