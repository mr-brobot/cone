{ pkgs ? import <nixpkgs> {} }:
pkgs.mkShell {
  packages = with pkgs; [
    protobuf
    python3
    python3Packages.hidapi
    python3Packages.liquidctl
  ];
}
