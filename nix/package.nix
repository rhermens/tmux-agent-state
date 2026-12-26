{
  lib,
  rustPlatform,
  makeWrapper,
  tmux,
}:

rustPlatform.buildRustPackage {
  pname = "tmux-agent-state";
  version = (lib.importTOML ../Cargo.toml).package.version;

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../config.toml
      ../src
    ];
  };
  cargoLock.lockFile = ../Cargo.lock;

  nativeBuildInputs = [ makeWrapper ];

  postInstall = ''
    wrapProgram "$out/bin/tmux-agent-state" \
      --suffix PATH : ${lib.makeBinPath [ tmux ]}
  '';

  meta = {
    description = "Watch Pi and Claude Code activity in tmux";
    mainProgram = "tmux-agent-state";
    platforms = lib.platforms.linux ++ lib.platforms.darwin;
  };
}
