# Same build box as .github/workflows/release.yml, run as arm64 (emulated on x86).
FROM rust:1-bullseye

RUN set -eu; \
    sed -i '/bullseye-security/d' /etc/apt/sources.list; \
    apt-get -o Acquire::Check-Valid-Until=false update; \
    apt-get install -y --no-install-recommends zip unzip cmake; \
    rm -rf /var/lib/apt/lists/*; \
    curl -fsSL https://taskfile.dev/install.sh | sh -s -- -b /usr/local/bin; \
    curl -fsSL https://bun.sh/install | BUN_INSTALL=/usr/local bash -s "bun-v1.2.6"
