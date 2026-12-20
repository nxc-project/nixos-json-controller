paths: nixos:
let
  lookup = set: path:
    if path == [] then set
    else if builtins.isAttrs set && builtins.hasAttr (builtins.head path) set
    then lookup (builtins.getAttr (builtins.head path) set) (builtins.tail path)
    else null;
  available = path:
    let
      pkg = lookup nixos.pkgs path;
      # Nixpkgs check-meta incorporates the actual host platform, problems,
      # license predicates and configuration overrides. Avoid forcing drvPath.
      check = builtins.isAttrs pkg && pkg ? outPath && pkg ? name
        && (pkg.meta.available or true)
        && builtins.isString pkg.name && pkg.name != "";
      result = builtins.tryEval check;
    in if result.success then result.value else null;
in map available paths
