{

  lib,
  fetchurl,
  appimageTools,
  makeDesktopItem,
  ...
}:
let
  pname = "exiled-exchange-2";
  version = "0.13.10";
  icon = ../static/TransferOrb.png;
  desktopItem = makeDesktopItem {
    inherit icon;
    desktopName = "Exiled Exchange 2";
    name = pname;
    exec = pname;
  };
in

appimageTools.wrapType2 {
  inherit pname version;
  src = fetchurl {
    url = "https://github.com/Kvan7/Exiled-Exchange-2/releases/download/v${version}/Exiled-Exchange-2-${version}.AppImage";
    hash = "sha256-mQNUJptaObbEMtBLCgJn7A6nmgVpl4o0JWTg6FH20U0=";
  };

  extraInstallCommands = ''
    mkdir -p $out/share/applications
    ln -s ${desktopItem}/share/applications/* $out/share/applications/
  '';

  meta = with lib; {
    description = "Path of Exile 2 trading app for price checking";
    mainProgram = "exiled-exchange-2";
    homepage = "https://github.com/Kvan7/Exiled-Exchange-2";
    license = licenses.mit;
    maintainers = with maintainers; [ notohh ];
  };
}
