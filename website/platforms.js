(function (root) {
  // meta.mac / meta.windows come from /api/release. Unknown meta keeps Mac
  // visible and hides Windows, which has no published installer yet.
  function applyButtons(els, meta, windowsVisitor) {
    const known = meta && (Object.prototype.hasOwnProperty.call(meta, "mac") || Object.prototype.hasOwnProperty.call(meta, "windows"));
    const macOn = known ? Boolean(meta.mac) : true;
    const winOn = known ? Boolean(meta.windows) : false;
    if (els.mac) els.mac.hidden = !macOn;
    if (els.windows) els.windows.hidden = !winOn;
    const prefer = windowsVisitor && winOn ? "windows" : macOn ? "mac" : winOn ? "windows" : null;
    if (els.macGuide) els.macGuide.hidden = !macOn || prefer === "windows";
    if (els.windowsGuide) els.windowsGuide.hidden = prefer !== "windows";
    if (els.mac && els.windows) {
      els.mac.className = prefer === "windows" ? "dl-alt" : "primary";
      els.windows.className = prefer === "windows" ? "primary" : "dl-alt";
      if (prefer === "windows" && typeof els.mac.before === "function") els.mac.before(els.windows);
    }
    return prefer;
  }

  root.tokenmaxxPlatforms = { applyButtons };
})(typeof globalThis !== "undefined" ? globalThis : this);
