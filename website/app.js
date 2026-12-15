/* ==========================================================================
   tokenmaxx for macOS, Taste Skill v2 Interactivity & Choreographed Reveals
   ========================================================================== */
(function () {
  'use strict';

  // -------------------------------------------------------------------------
  // 1. Scroll Reveals (once per element, safe fallback if observer never fires)
  // -------------------------------------------------------------------------
  var revealTargets = document.querySelectorAll('[data-reveal]');
  if (revealTargets.length) {
    if (!('IntersectionObserver' in window)) {
      revealTargets.forEach(function (el) { el.classList.add('is-in'); });
    } else {
      var io = new IntersectionObserver(function (entries) {
        entries.forEach(function (entry) {
          if (!entry.isIntersecting) return;
          entry.target.classList.add('is-in');
          io.unobserve(entry.target);
        });
      }, { rootMargin: '120px 0px 120px 0px', threshold: 0.01 });
      revealTargets.forEach(function (el) { io.observe(el); });
      window.addEventListener('load', function () {
        setTimeout(function () {
          revealTargets.forEach(function (el) {
            var r = el.getBoundingClientRect();
            if (r.top < window.innerHeight && r.bottom > 0) el.classList.add('is-in');
          });
        }, 2200);
      });
    }
  }

  // -------------------------------------------------------------------------
  // 2. Reduced-motion video sync (pause silent loop & show poster)
  // -------------------------------------------------------------------------
  if (window.matchMedia) {
    var calm = window.matchMedia('(prefers-reduced-motion: reduce)');
    var videos = document.querySelectorAll('video[autoplay]');
    var syncVideos = function () {
      videos.forEach(function (v) {
        if (calm.matches) {
          v.removeAttribute('autoplay');
          v.pause();
        } else {
          v.play().catch(function () {});
        }
      });
    };
    syncVideos();
    if (calm.addEventListener) calm.addEventListener('change', syncVideos);
  }

  // -------------------------------------------------------------------------
  // 3. Hero Working tokenmaxx Approval HUD Fragment (data-ui)
  // -------------------------------------------------------------------------
  var SCENARIOS = {
    forcepush: {
      title: 'Force push and recursive delete',
      sub: 'Claude Code in ~/src/payments-api',
      risk: 'Critical',
      cmd: 'rm -rf dist/ && git push --force origin main',
      via: 'PreToolUse',
      rule: 'guard_force_push',
      signoff: 'Touch ID',
      allowLabel: 'Approve with Touch ID',
      blockedMsg: 'Blocked by tokenmaxx. Workspace untouched.',
      allowedMsg: 'Approved via Touch ID. APFS snapshot saved first.'
    },
    ssh: {
      title: 'Read private SSH identity key',
      sub: 'Cursor in ~/src/infra-terraform',
      risk: 'Kernel block',
      cmd: 'python3 -c "print(open(\'~/.ssh/id_ed25519\').read())"',
      via: 'beforeShellExecution',
      rule: 'darwin_seatbelt',
      signoff: 'Denied by OS',
      allowLabel: 'Approve once',
      blockedMsg: 'Seatbelt returned EPERM. SSH key never opened.',
      allowedMsg: 'Command logged. Seatbelt keeps ~/.ssh sealed.'
    },
    mcp: {
      title: 'MCP tool: postgres / execute_sql',
      sub: 'Antigravity via airlock proxy',
      risk: 'High risk',
      cmd: 'tools/call postgres.execute_sql {"sql": "DROP TABLE users;"}',
      via: 'airlock proxy',
      rule: 'gate_mcp_tools',
      signoff: 'Confirmation',
      allowLabel: 'Allow call',
      blockedMsg: 'JSON-RPC denial returned. Table untouched.',
      allowedMsg: 'Call forwarded. Output capped at 16 KB and scrubbed.'
    }
  };

  var hudEl = document.getElementById('heroHud');
  var hudTitle = document.getElementById('hudTitle');
  var hudSubtitle = document.getElementById('hudSubtitle');
  var hudRisk = document.getElementById('hudRisk');
  var hudCommand = document.getElementById('hudCommand');
  var hudVia = document.getElementById('hudVia');
  var hudRule = document.getElementById('hudRule');
  var hudSignoff = document.getElementById('hudSignoff');
  var hudClock = document.getElementById('hudClock');
  var hudDeny = document.getElementById('hudDeny');
  var hudAllow = document.getElementById('hudAllow');
  var hudBarPending = document.getElementById('hudBarPending');
  var hudBarResolved = document.getElementById('hudBarResolved');
  var hudOutcomeText = document.getElementById('hudOutcomeText');
  var hudReset = document.getElementById('hudReset');
  var hudTabs = document.getElementById('hudTabs');

  var hudState = { key: 'forcepush', secs: 28, paused: false, resolved: false, inView: true };

  function paintHudClock() {
    if (!hudClock) return;
    hudClock.textContent = hudState.paused
      ? 'Paused (' + hudState.secs + 's left)'
      : 'Auto-deny in ' + hudState.secs + 's';
  }

  function loadScenario(key) {
    var sc = SCENARIOS[key] || SCENARIOS.forcepush;
    hudState.key = key;
    hudState.secs = 28;
    hudState.resolved = false;
    if (hudTitle) hudTitle.textContent = sc.title;
    if (hudSubtitle) hudSubtitle.textContent = sc.sub;
    if (hudRisk) hudRisk.textContent = sc.risk;
    if (hudCommand) hudCommand.textContent = sc.cmd;
    if (hudVia) hudVia.textContent = sc.via;
    if (hudRule) hudRule.textContent = sc.rule;
    if (hudSignoff) hudSignoff.textContent = sc.signoff;
    if (hudAllow) hudAllow.textContent = sc.allowLabel;
    if (hudBarPending) hudBarPending.hidden = false;
    if (hudBarResolved) hudBarResolved.hidden = true;
    paintHudClock();
  }

  function resolveHud(approved) {
    var sc = SCENARIOS[hudState.key] || SCENARIOS.forcepush;
    hudState.resolved = true;
    if (hudBarPending) hudBarPending.hidden = true;
    if (hudBarResolved) hudBarResolved.hidden = false;
    if (hudOutcomeText) hudOutcomeText.textContent = approved ? sc.allowedMsg : sc.blockedMsg;
  }

  if (hudTabs) {
    hudTabs.addEventListener('click', function (e) {
      var btn = e.target.closest('[data-scenario]');
      if (!btn) return;
      hudTabs.querySelectorAll('[data-scenario]').forEach(function (b) {
        var active = b === btn;
        b.classList.toggle('is-active', active);
        b.setAttribute('aria-selected', active ? 'true' : 'false');
      });
      loadScenario(btn.getAttribute('data-scenario'));
    });
  }

  if (hudDeny) hudDeny.addEventListener('click', function () { resolveHud(false); });
  if (hudAllow) hudAllow.addEventListener('click', function () { resolveHud(true); });
  if (hudReset) hudReset.addEventListener('click', function () { loadScenario(hudState.key); });

  if (hudEl) {
    hudEl.addEventListener('pointerenter', function () { hudState.paused = true; paintHudClock(); });
    hudEl.addEventListener('pointerleave', function () { hudState.paused = false; paintHudClock(); });
    hudEl.addEventListener('focusin', function () { hudState.paused = true; paintHudClock(); });
    hudEl.addEventListener('focusout', function (e) {
      if (!hudEl.contains(e.relatedTarget)) { hudState.paused = false; paintHudClock(); }
    });
    if ('IntersectionObserver' in window) {
      new IntersectionObserver(function (entries) {
        if (entries[0]) hudState.inView = entries[0].isIntersecting;
      }, { threshold: 0.2 }).observe(hudEl);
    }
  }

  setInterval(function () {
    if (hudState.resolved || hudState.paused || !hudState.inView || document.hidden) return;
    hudState.secs -= 1;
    if (hudState.secs <= 0) {
      hudState.secs = 0;
      resolveHud(false);
    } else {
      paintHudClock();
    }
  }, 1000);

  loadScenario('forcepush');

  // -------------------------------------------------------------------------
  // 4. Blown-Up Protection Mode Control (Swaps Cobalt/Sand field + word)
  // -------------------------------------------------------------------------
  var MODES = {
    read_only: {
      field: 'cobalt',
      word: 'sealed',
      status: 'Darwin Seatbelt active. Blocking writes outside workspace and reads inside ~/.ssh, ~/.aws, and Keychains.'
    },
    strict: {
      field: 'sand',
      word: 'guarded',
      status: 'Every file write, git mutation, and high-risk MCP call pauses for Touch ID before executing.'
    },
    active: {
      field: 'cobalt',
      word: 'moving',
      status: 'Safe reads and builds run at native speed. Destructive commands and credential paths still ask first.'
    },
    paused: {
      field: 'sand',
      word: 'logged',
      status: 'Firewall paused temporarily. Local audit log and secret redaction remain active on every run.'
    }
  };

  var showcaseSection = document.getElementById('control');
  var modeWord = document.getElementById('modeWord');
  var giantSwitch = document.getElementById('giantModeSwitch');
  var giantStatus = document.getElementById('giantModeStatus');

  if (giantSwitch && showcaseSection) {
    giantSwitch.addEventListener('click', function (e) {
      var opt = e.target.closest('[data-mode]');
      if (!opt) return;
      var key = opt.getAttribute('data-mode');
      var cfg = MODES[key] || MODES.read_only;
      giantSwitch.querySelectorAll('[data-mode]').forEach(function (b) {
        var on = b === opt;
        b.classList.toggle('is-on', on);
        b.setAttribute('aria-checked', on ? 'true' : 'false');
      });
      showcaseSection.setAttribute('data-mode-field', cfg.field);
      if (modeWord) modeWord.textContent = cfg.word;
      if (giantStatus) giantStatus.textContent = cfg.status;
    });
  }

  // -------------------------------------------------------------------------
  // 5. THE ONE LIVE THING: 400M-Token Payback Slider ($100 lifetime license)
  // -------------------------------------------------------------------------
  var rateGroup = document.getElementById('rateGroup');
  var dailySlider = document.getElementById('dailyTokens');
  var dailyReadout = document.getElementById('dailyReadout');
  var breakEvenNum = document.getElementById('breakEvenNum');
  var paybackSummary = document.getElementById('paybackSummary');
  var paybackFormula = document.getElementById('paybackFormula');

  var calc = { rate: 0.25, dailyM: 5, price: 100 };

  function fmtM(m) {
    var r = Math.round(m * 10) / 10;
    return (r % 1 === 0 ? String(Math.round(r)) : r.toFixed(1)) + 'M';
  }

  function updatePayback() {
    var neededM = calc.price / calc.rate;
    var days = Math.max(1, Math.ceil(neededM / calc.dailyM));
    var yearGross = calc.dailyM * 365 * calc.rate;
    var yearNet = Math.round(yearGross - calc.price);
    var rateStr = calc.rate === 0.25 ? '$0.25' : '$' + calc.rate.toFixed(0);
    var volStr = fmtM(neededM);

    if (dailyReadout) dailyReadout.textContent = calc.dailyM + 'M / day';
    if (breakEvenNum) breakEvenNum.textContent = volStr;
    if (paybackSummary) {
      var dayText = days === 1 ? '1 day' : days + ' days';
      paybackSummary.textContent = yearNet >= 0
        ? 'Recovers $100 in ' + dayText + '. Leaves $' + yearNet.toLocaleString() + ' net saved in year one.'
        : 'Recovers $' + Math.round(yearGross).toLocaleString() + ' in year one (' + dayText + ' to full break-even).';
    }
    if (paybackFormula) {
      var tier = calc.rate === 0.25 ? 'cached tokens' : 'tokens';
      paybackFormula.textContent =
        'tokenmaxx batches multi-step searches into one call, distills web pages under 8.8 KB, and caps MCP payloads at 16 KB. At ' +
        rateStr + ' per million ' + tier + ', ' + volStr + ' saved tokens pays back your entire $100 license.';
    }
  }

  if (rateGroup) {
    rateGroup.addEventListener('click', function (e) {
      var btn = e.target.closest('[data-rate]');
      if (!btn) return;
      rateGroup.querySelectorAll('[data-rate]').forEach(function (b) {
        var on = b === btn;
        b.classList.toggle('is-on', on);
        b.setAttribute('aria-checked', on ? 'true' : 'false');
      });
      var v = parseFloat(btn.getAttribute('data-rate'));
      if (isFinite(v) && v > 0) {
        calc.rate = v;
        updatePayback();
      }
    });
  }

  if (dailySlider) {
    dailySlider.addEventListener('input', function () {
      var v = parseInt(dailySlider.value, 10);
      if (isFinite(v) && v > 0) {
        calc.dailyM = v;
        updatePayback();
      }
    });
  }

  updatePayback();
})();
