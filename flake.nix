{
  description = "Inline AI autocomplete for every text field on Linux";

  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/c555305170f8bdcc9d420912c04cdf3d6d61d08c";
  };

  outputs = { self, nixpkgs }:
    let
      inherit (nixpkgs) lib;
      pkgs = nixpkgs.legacyPackages.x86_64-linux;
      schemas = p: "${p}/share/gsettings-schemas/${p.name}";
      libs = with pkgs; [ wayland libxkbcommon cairo pango glib gtk4 libadwaita ];

      # Builds x86-64 binaries on an ARM machine (scripts/bb): a native rustc,
      # clang and lld, with the x86-64 libraries fetched from the binary cache.
      cross =
        let
          arm = nixpkgs.legacyPackages.aarch64-linux;
          target = "x86_64-unknown-linux-gnu";
          closure = lib.closePropagation (libs ++ map lib.getDev libs);
          each = output: lib.unique (map (p: lib.getOutput output p) closure);
          glibc = pkgs.glibc;
          gcc = pkgs.stdenv.cc.cc;
          gccLib = "${gcc}/lib/gcc/x86_64-unknown-linux-gnu/${gcc.version}";
          cc = arm.writeShellScript "x86_64-cc" ''
            link=1
            for a in "$@"; do case "$a" in -c|-E|-S|-M|-MM) link= ;; esac; done
            args=(--target=x86_64-unknown-linux-gnu --sysroot=/nonexistent
              -isystem ${glibc.dev}/include)
            if [ "$link" ]; then
              args+=(-fuse-ld=${arm.lld}/bin/ld.lld -B${glibc}/lib -B${gccLib}
                -L${glibc}/lib -L${gccLib} -L${gcc.lib}/lib
                ${lib.concatMapStringsSep " " (p: "-L${lib.getLib p}/lib") libs}
                -Wl,--dynamic-linker=${glibc}/lib/ld-linux-x86-64.so.2
                -Wl,-rpath,${lib.makeLibraryPath (libs ++ [ gcc.lib glibc ])})
            fi
            exec ${arm.llvmPackages.clang-unwrapped}/bin/clang \
              -resource-dir ${arm.llvmPackages.clang}/resource-root "''${args[@]}" "$@"
          '';
        in
        arm.mkShellNoCC {
          nativeBuildInputs = [
            arm.pkg-config-unwrapped # rustc comes from the machine's rustup
          ];
          CARGO_BUILD_TARGET = target;
          # Build scripts and macros run there, with the C library that the
          # machine's rustc uses.
          CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER = "/usr/bin/cc";
          CC_aarch64_unknown_linux_gnu = "/usr/bin/cc";
          CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER = "${cc}";
          CC_x86_64_unknown_linux_gnu = "${cc}";
          AR_x86_64_unknown_linux_gnu = "${arm.llvmPackages.llvm}/bin/llvm-ar";
          PKG_CONFIG_ALLOW_CROSS = "1";
          PKG_CONFIG_PATH = lib.concatMapStringsSep ":" (p: "${p}/lib/pkgconfig:${p}/share/pkgconfig") (each "dev");
        };
    in
    {
      packages = lib.genAttrs [ "x86_64-linux" "aarch64-linux" ] (system: rec {
        kammil = nixpkgs.legacyPackages.${system}.callPackage ./packaging/package.nix { };
        default = kammil;
      });

      nixosModules.default = import ./packaging/module.nix self;

      checks.x86_64-linux.module =
        let
          system = lib.nixosSystem {
            modules = [
              self.nixosModules.default
              {
                nixpkgs.hostPlatform = "x86_64-linux";
                system.stateVersion = lib.trivial.release;
                services.kammil.enable = true;
              }
            ];
          };
        in
        pkgs.runCommand "kammil-module" { } ''
          units=${system.config.environment.etc."systemd/user".source}
          grep -q "^ExecStart=${self.packages.x86_64-linux.default}/bin/kammil-daemon$" $units/kammil.service
          grep -q "llama-cpp" $units/kammil.service.d/overrides.conf
          grep -q "KAMMIL_DICTIONARIES=" $units/kammil.service.d/overrides.conf
          test -e $units/graphical-session.target.wants/kammil.service
          touch $out
        '';

      devShells.aarch64-linux.default = cross;
      # Programs for tests/realapps.sh.
      devShells.x86_64-linux.apps = pkgs.mkShell {
        inputsFrom = [ self.devShells.x86_64-linux.default ];
        packages = [ pkgs.firefox pkgs.chromium pkgs.gnome-text-editor ];
        inherit (self.devShells.x86_64-linux.default) KAMMIL_MESA KAMMIL_DICTIONARIES KAMMIL_ATSPI;
      };

      devShells.x86_64-linux.ai = pkgs.mkShellNoCC { packages = [ pkgs.llama-cpp ]; };

      devShells.x86_64-linux.default = pkgs.mkShell {
        nativeBuildInputs = with pkgs; [
          cargo rustc clippy rustfmt pkg-config
          # Nested, headless test desktop.
          # Plain Sway: the wrapped one starts a D-Bus that needs files in /etc.
          sway-unwrapped python3 niri grim jq
        ];
        shellHook = ''
          export XDG_DATA_DIRS=${pkgs.adwaita-icon-theme}/share:${schemas pkgs.gtk4}:${schemas pkgs.gsettings-desktop-schemas}:''${XDG_DATA_DIRS:-/usr/local/share:/usr/share}
        '';
        # For the desktop tests with SOFTWARE=1.
        KAMMIL_MESA = "${pkgs.mesa}";
        KAMMIL_DICTIONARIES = "${pkgs.hunspellDicts.en_US}/share/hunspell";
        # For tests/screen.sh.
        KAMMIL_ATSPI = "${pkgs.at-spi2-core}/libexec";
        buildInputs = libs ++ [ pkgs.adwaita-icon-theme pkgs.dbus pkgs.gnome-keyring ];
      };
    };
}
