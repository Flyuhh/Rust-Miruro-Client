#!/usr/bin/env bash
# next: reads the released tags and prints the number of the next release.
#       That is the version in Cargo.toml if it is newer than every release,
#       otherwise the newest release with its last number raised by one.
# set:  writes a version into Cargo.toml and Cargo.lock.
set -euo pipefail

case "${1:-}" in
  next)
    current=$(sed -n 's/^version = "\([0-9.]*\)".*/\1/p' Cargo.toml | head -1)
    newest=$(tr -d '\r' | sed -nE 's/^v([0-9]+\.[0-9]+\.[0-9]+)$/\1/p' | sort -V | tail -1)
    if [[ -z "$newest" ]]; then
      echo "$current"
    elif [[ "$current" != "$newest" && "$(printf '%s\n' "$current" "$newest" | sort -V | tail -1)" == "$current" ]]; then
      echo "$current"
    else
      echo "${newest%.*}.$((${newest##*.} + 1))"
    fi
    ;;
  set)
    [[ "${2:-}" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "usage: $0 set X.Y.Z" >&2; exit 1; }
    sed -i.bak "s/^version = \"[^\"]*\"/version = \"$2\"/" Cargo.toml
    sed -i.bak "/^name = \"miruro\"/{n;s/^version = \"[^\"]*\"/version = \"$2\"/;}" Cargo.lock
    rm Cargo.toml.bak Cargo.lock.bak
    ;;
  *)
    echo "usage: $0 next | set X.Y.Z" >&2
    exit 1
    ;;
esac
