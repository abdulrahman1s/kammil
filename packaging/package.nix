{ lib, rustPlatform, pkg-config, aws-lc, wrapGAppsHook4, gtk4, libadwaita, libxkbcommon, adwaita-icon-theme }:

rustPlatform.buildRustPackage {
  pname = "kammil";
  version = (lib.importTOML ../Cargo.toml).workspace.package.version;
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [ ../Cargo.toml ../Cargo.lock ../crates ../packaging ../browser ../LICENSE ];
  };
  cargoLock.lockFile = ../Cargo.lock;
  cargoBuildFlags = [ "-p" "kammil-daemon" "-p" "kammil-app" ];
  doCheck = false; # CI runs the tests

  nativeBuildInputs = [ pkg-config wrapGAppsHook4 ];
  buildInputs = [ aws-lc gtk4 libadwaita libxkbcommon adwaita-icon-theme ];

  postInstall = ''
    id=io.github.abdulrahman1s.Kammil.Settings
    install -Dm644 packaging/$id.desktop -t $out/share/applications
    install -Dm644 packaging/$id.svg -t $out/share/icons/hicolor/scalable/apps
    install -Dm644 packaging/kammil.service -t $out/lib/systemd/user
    install -Dm644 browser/* -t $out/share/kammil/browser
    install -Dm644 LICENSE -t $out/share/licenses/kammil
    substituteInPlace $out/lib/systemd/user/kammil.service --replace-fail /usr/bin/kammil-daemon $out/bin/kammil-daemon
  '';

  meta = {
    description = "AI autocomplete at the caret, in every app";
    homepage = "https://github.com/abdulrahman1s/kammil";
    license = lib.licenses.mit;
    platforms = lib.platforms.linux;
    mainProgram = "kammil-app";
  };
}
