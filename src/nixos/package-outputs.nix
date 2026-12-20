paths: nixos:
let
  lookup = set: path:
    if path == [] then set
    else if builtins.isAttrs set && builtins.hasAttr (builtins.head path) set
    then lookup (builtins.getAttr (builtins.head path) set) (builtins.tail path)
    else null;
  # Match buildEnv's chosenOutputs. The declaration serializes to the
  # original outPath even when only bin/man are linked into system.path.
  outputs = pkg:
    let
      get = name: (builtins.getAttr name pkg).outPath;
      selected = if !(pkg.outputSpecified or false) && pkg.meta.outputsToInstall or null != null
        then map get pkg.meta.outputsToInstall else [ pkg.outPath ];
      extra = nixos.config.environment.extraOutputsToInstall or [];
    in {
      declared = pkg.outPath;
      linked = selected ++ map get (builtins.filter (name: builtins.hasAttr name pkg) extra);
    };
  resolve = path:
    let
      pkg = lookup nixos.pkgs path;
      value = if builtins.isAttrs pkg && pkg ? outPath then outputs pkg else null;
      result = builtins.tryEval (builtins.deepSeq value value);
    in if result.success then result.value else null;
in map resolve paths
