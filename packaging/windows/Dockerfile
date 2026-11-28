# Ambiente de compilação cruzada: Linux → Windows x64 (MinGW) + NSIS para o instalador.
FROM rust:1.86-bookworm

RUN apt-get update \
 && apt-get install -y --no-install-recommends gcc-mingw-w64-x86-64 g++-mingw-w64-x86-64 binutils-mingw-w64-x86-64 nsis zip \
 && rm -rf /var/lib/apt/lists/* \
 && rustup target add x86_64-pc-windows-gnu

ENV CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
    CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc \
    CXX_x86_64_pc_windows_gnu=x86_64-w64-mingw32-g++ \
    AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar \
    RC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-windres \
    WINDRES=x86_64-w64-mingw32-windres

WORKDIR /src
