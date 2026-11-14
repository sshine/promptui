# Single source of truth for the flake's inputs. `flake.nix` is generated from
# this module by flake-file; run `nix run .#write-flake` after changing inputs.
{ inputs, ... }:
{
  imports = [ inputs.flake-file.flakeModules.dendritic ];

  flake-file = {
    description = "A TUI widget collection for Ratatui based on OpenCode's CLI";

    # The dendritic module defaults the output expression to importing
    # ./modules, but this repository keeps its modules in ./nix.
    outputs = "inputs: inputs.flake-parts.lib.mkFlake { inherit inputs; } (inputs.import-tree ./nix)";

    inputs = {
      nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
      flake-parts.url = "github:hercules-ci/flake-parts";

      rust-overlay = {
        url = "github:oxalica/rust-overlay";
        inputs.nixpkgs.follows = "nixpkgs";
      };

      crate2nix = {
        url = "github:nix-community/crate2nix";
        inputs.nixpkgs.follows = "nixpkgs";
        inputs.devshell.follows = "devshell";
        inputs.flake-parts.follows = "flake-parts";
      };

      treefmt-nix = {
        url = "github:numtide/treefmt-nix";
        inputs.nixpkgs.follows = "nixpkgs";
      };

      devshell = {
        url = "github:numtide/devshell";
        inputs.nixpkgs.follows = "nixpkgs";
      };

      hk-nix = {
        url = "github:nix-tools/hk-nix";
        inputs.nixpkgs.follows = "nixpkgs";
        inputs.flake-parts.follows = "flake-parts";
        inputs.treefmt-nix.follows = "treefmt-nix";
        inputs.import-tree.follows = "import-tree";
      };

      import-tree.url = "github:denful/import-tree";
    };
  };
}
