# nix eval --impure --file tests/package-availability.nix
let
  check = import ../src/nixos/package-availability.nix;
  test = config:
    let p = import (builtins.getFlake (toString ../.)).inputs.nixpkgs { inherit config; };
        mk = meta: p.hello.overrideAttrs { inherit meta; };
    in check [ ["normal"] ["platform"] ["broken"] ["unfree"] ["failure"] ["missing"] ] {
      pkgs = {
        normal = p.hello;
        platform = mk { platforms = [ "aarch64-darwin" ]; };
        broken = mk { broken = true; };
        unfree = mk { license = p.lib.licenses.unfree; };
        failure = throw "unknown";
      };
    };
in
assert test {} == [ true false false false null false ];
assert test { allowBroken = true; allowUnsupportedSystem = true; allowUnfreePredicate = pkg: pkg.pname == "hello"; } == [ true true true true null false ];
true
