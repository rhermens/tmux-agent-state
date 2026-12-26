{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.services.tmux-agent-state;
  executable = lib.getExe cfg.package;
in
{
  options.services.tmux-agent-state = {
    enable = lib.mkEnableOption "the tmux agent activity watcher";

    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.callPackage ./package.nix {
        tmux = if config.programs.tmux.package != null then config.programs.tmux.package else pkgs.tmux;
      };
      defaultText = lib.literalExpression "the tmux-agent-state package from this flake";
      description = "Package used to run the watcher.";
    };
  };

  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion = pkgs.stdenv.hostPlatform.isLinux || pkgs.stdenv.hostPlatform.isDarwin;
        message = "services.tmux-agent-state requires Linux or macOS.";
      }
    ];

    systemd.user.services.tmux-agent-state = lib.mkIf pkgs.stdenv.hostPlatform.isLinux {
      Unit.Description = "Watch Pi and Claude Code activity in tmux";
      Service = {
        ExecStart = executable;
        Environment = [
          # tmux replaces tab delimiters in list-panes output without a UTF-8 locale.
          "LC_ALL=C.UTF-8"
          (builtins.toJSON "XDG_CONFIG_HOME=${lib.replaceStrings [ "%" ] [ "%%" ] config.xdg.configHome}")
        ];
        Restart = "on-failure";
        RestartSec = "5s";
      };
      Install.WantedBy = [ "default.target" ];
    };

    launchd.agents.tmux-agent-state = lib.mkIf pkgs.stdenv.hostPlatform.isDarwin {
      enable = true;
      config = {
        ProgramArguments = [ executable ];
        EnvironmentVariables = {
          LC_ALL = "en_US.UTF-8";
          XDG_CONFIG_HOME = config.xdg.configHome;
        };
        RunAtLoad = true;
        KeepAlive.SuccessfulExit = false;
      };
    };
  };
}
