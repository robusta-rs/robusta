#!/bin/bash
# Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/.devcontainer/postCreateCommand.sh
set -eu

sudo chown -R "$(whoami)" "$(pwd)/target"

# cargo binstall (NOTE: update the commit when the script changes)
curl -L --proto '=https' --tlsv1.2 -sSf https://raw.githubusercontent.com/cargo-bins/cargo-binstall/81e0fe95375c137eb585d6d9df4d243fcb6ca130/install-from-binstall-release.sh | bash

just init
