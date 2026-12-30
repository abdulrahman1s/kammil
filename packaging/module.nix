self:
{ config, lib, pkgs, ... }:

let
  cfg = config.services.kammil;
in
{
  options.services.kammil = {
    enable = lib.mkEnableOption "Kammil, AI autocomplete at the caret";
    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
      defaultText = lib.literalExpression "kammil.packages.\${system}.default";
      description = "The Kammil package.";
    };
    llama = lib.mkOption {
      type = lib.types.nullOr lib.types.package;
      default = pkgs.llama-cpp-vulkan;
      defaultText = lib.literalExpression "pkgs.llama-cpp-vulkan";
      description = "The llama.cpp that runs the local AI, or null to use only cloud services.";
    };
    dictionaries = lib.mkOption {
      type = lib.types.listOf lib.types.package;
      default = [ pkgs.hunspellDicts.en_US ];
      defaultText = lib.literalExpression "[ pkgs.hunspellDicts.en_US ]";
      description = "Hunspell dictionaries for correcting typing mistakes: US English, Arabic and the system language are used.";
    };
  };

  config = lib.mkIf cfg.enable {
    warnings = lib.optional config.i18n.inputMethod.enable
      "services.kammil: only one input method can run at a time, so Kammil will not work beside i18n.inputMethod.";
    environment.systemPackages = [ cfg.package ];
    systemd.packages = [ cfg.package ];
    environment.pathsToLink = [ "/share/kammil" ]; # the browser extension
    # For the text around the field. Without this NixOS tells apps not to share it.
    services.gnome.at-spi2-core.enable = lib.mkDefault true;
    systemd.user.services.kammil = {
      wantedBy = [ "graphical-session.target" ];
      path = lib.optional (cfg.llama != null) cfg.llama;
      environment.KAMMIL_DICTIONARIES = lib.concatMapStringsSep ":" (d: "${d}/share/hunspell") cfg.dictionaries;
    };
  };
}
