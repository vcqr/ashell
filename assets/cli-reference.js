/* ============================================================
   AShell Agent CLI 命令参考页（cli-reference.html）
   全量子命令 / 参数分组 / 版本过滤 / 即时搜索 / MCP 工具 schema
   ============================================================ */
(function () {
  "use strict";

  var C = window.AShellCliDocs;
  var D = window.ASHELL_CLI_DATA || { groups: [], globalOptions: [], commands: [], mcpTools: [] };

  var GROUPS = D.groups || [];
  var query = "";
  var activeGroup = "all";
  var allOpen = false;
  var records = [];
  var toolRecords = [];

  var L = {
    zh: {
      perm: "所需权限",
      globalOpts: "全局参数",
      globalOptsNote: "以下 4 个参数在所有子命令中都可用，既可放在子命令前，也可放在子命令后：",
      seeAbove: "查看完整说明与默认值 →",
      pos: "位置参数",
      opts: "选项",
      next: "下一版本（dev）",
      inStable: "v0.12.1 可用",
      req: "必填",
      reqYes: "必填",
      optNo: "可选",
      param: "参数",
      type: "类型",
      default: "默认值",
      desc: "说明",
      none: "无",
      noParams: "此工具无输入参数。",
      cliEq: "对应 CLI：",
      mcpOnlyNote: "仅 MCP 提供",
      expandExamples: "展开使用示例",
      examples: "使用示例",
      matchedOptions: "已按搜索条件筛选出匹配的参数项。",
      mcpIntro: "每个工具的 JSON 参数如下。带「必填」标记的参数不可省略；工具列表 tools/list 会按当前令牌能力位过滤，只返回你有权调用的工具。",
      groupLabels: {
        all: "全部",
        discover: "主机与会话",
        exec: "命令执行",
        "hosts-write": "主机库写操作",
        sftp: "文件传输",
        jobs: "后台任务",
        integration: "审计与服务集成"
      }
    },
    en: {
      perm: "Permission",
      globalOpts: "Global options",
      globalOptsNote: "These four options apply to every subcommand and may appear before or after the subcommand name:",
      seeAbove: "See full description and defaults →",
      pos: "Positional arguments",
      opts: "Options",
      next: "Next release (dev)",
      inStable: "In v0.12.1",
      req: "Required",
      reqYes: "Required",
      optNo: "Optional",
      param: "Parameter",
      type: "Type",
      default: "Default",
      desc: "Description",
      none: "—",
      noParams: "This tool takes no input parameters.",
      cliEq: "CLI equivalent:",
      mcpOnlyNote: "Only exposed via MCP",
      expandExamples: "Show usage examples",
      examples: "Usage examples",
      matchedOptions: "Showing only options matching your search.",
      mcpIntro: "JSON input schema for each tool. Parameters marked Required must be provided. tools/list filters out tools your current token lacks permission to call.",
      groupLabels: {
        all: "All",
        discover: "Hosts & sessions",
        exec: "Execution",
        "hosts-write": "Host writes",
        sftp: "File transfer",
        jobs: "Background jobs",
        integration: "Audit & integration"
      }
    }
  };

  function l() { return L[C.getLang()] || L.zh; }
  function tr(key) { return l()[key]; }

  function plain(html) {
    var div = document.createElement("div");
    div.innerHTML = html || "";
    return (div.textContent || div.innerText || "").toLowerCase();
  }

  function slug(text) {
    return String(text || "").replace(/^[<-]+|[->]+$/g, "").replace(/[^A-Za-z0-9_-]+/g, "-").replace(/^-|-$/g, "").toLowerCase();
  }

  function badgesHtml(item, isCmd) {
    var b = "";
    if (item.since === "dev") b += '<span class="badge badge--dev">' + C.esc(tr("next")) + "</span>";
    else if (isCmd) b += '<span class="badge badge--stable">' + C.esc(tr("inStable")) + "</span>";
    return b;
  }

  function renderArg(item, ctx, isPositional, index) {
    var id = isPositional ? ("arg-" + ctx.name + "-" + (index + 1)) : ((ctx.idPrefix || "opt-" + ctx.name + "-") + (item.id || slug(item.flag)));
    var sep = '<span class="arg-sep">, </span>';
    var flagsHtml = "<code>" + C.esc(item.flag) + "</code>";
    var aliases = item.aliases || [];
    for (var a = 0; a < aliases.length; a++) flagsHtml += sep + "<code>" + C.esc(aliases[a]) + "</code>";

    var meta = "";
    if (item.required) meta += '<span class="badge badge--req">' + C.esc(tr("req")) + "</span>";
    if (isPositional) meta += '<span class="badge badge--neutral">' + C.esc(tr("pos")) + "</span>";
    if (item.type) meta += '<span class="badge badge--type">' + C.esc(item.type) + "</span>";
    if (item.badge) meta += '<span class="badge badge--warn">' + C.esc(item.badge) + "</span>";
    meta += badgesHtml(item, false);

    var desc = C.pick(item.desc);
    var searchText = [
      item.flag, aliases.join(" "), item.type || "", item.default || "", (item.choices || []).join(" "),
      item.env || "", (item.conflicts || []).join(" "), plain(desc), plain(pts ? pts.join(" ") : ""), item.badge || ""
    ].join(" ").toLowerCase();

    var html = '<div class="arg-item" id="' + C.esc(id) + '" data-arg-search="' + C.esc(searchText) + '">'
      + '<h4>' + flagsHtml + '<a class="arg-anchor" href="#' + C.esc(id) + '" aria-label="Link to this option">¶</a></h4>'
      + (meta ? '<div class="arg-meta">' + meta + "</div>" : "")
      + '<div class="arg-desc"><p>' + desc + "</p>";

    var pts = item.points && C.pick(item.points);
    if (pts && pts.length) {
      html += "<ul>";
      for (var p = 0; p < pts.length; p++) html += "<li>" + pts[p] + "</li>";
      html += "</ul>";
    }

    if (item.default !== undefined && item.default !== null && item.default !== "") {
      html += '<div class="arg-fact"><strong>' + C.esc(C.t("ref.default")) + ':</strong><code>' + C.esc(item.default) + "</code></div>";
    }
    if (item.choices && item.choices.length) {
      html += '<div class="arg-fact"><strong>' + C.esc(C.t("ref.choices")) + ':</strong>';
      for (var c = 0; c < item.choices.length; c++) html += (c ? " " : "") + "<code>" + C.esc(item.choices[c]) + "</code>";
      html += "</div>";
    }
    var envVal = (item.envByVersion && item.envByVersion[C.getVersion()]) || item.env;
    if (envVal) {
      html += '<div class="arg-fact"><strong>' + C.esc(C.t("ref.env")) + ':</strong><code>' + C.esc(envVal) + "</code></div>";
    }
    if (item.conflicts && item.conflicts.length) {
      html += '<div class="arg-fact"><strong>' + C.esc(C.t("ref.conflicts")) + ':</strong>';
      for (var x = 0; x < item.conflicts.length; x++) html += (x ? " " : "") + "<code>" + C.esc(item.conflicts[x]) + "</code>";
      html += "</div>";
    }
    html += "</div>";

    if (item.example) {
      html += C.codeBlock(typeof item.example === "string" ? item.example : C.pick(item.example), {
        title: typeof item.exampleTitle === "string" ? item.exampleTitle : (item.exampleTitle ? C.pick(item.exampleTitle) : "example"),
        lang: item.exampleLang || "bash"
      });
    }
    html += "</div>";

    return { html: html, id: id, search: searchText };
  }

  function renderCommand(cmd) {
    var posHtml = "";
    var posRecords = [];
    var posItems = cmd.positionals || [];
    for (var i = 0; i < posItems.length; i++) {
      var pr = renderArg(posItems[i], { name: cmd.name }, true, i);
      posHtml += pr.html;
      posRecords.push({ html: pr.html, id: pr.id, search: pr.search });
    }

    var options = cmd.options || [];
    var optRecords = [];
    var groupsHtml = "";

    function groupBlock(title, desc, opts) {
      var gh = '<div class="arg-group" data-group-block="1"><h3>' + C.esc(title) + "</h3>";
      if (desc) gh += '<p class="arg-group__desc">' + C.esc(desc) + "</p>";
      var inner = "";
      for (var o = 0; o < opts.length; o++) {
        var r = renderArg(opts[o], { name: cmd.name }, false, o);
        inner += r.html;
        optRecords.push({ id: r.id, search: r.search });
      }
      gh += inner + "</div>";
      return { html: gh, count: opts.length };
    }

    if (cmd.groups && cmd.groups.length) {
      for (var g = 0; g < cmd.groups.length; g++) {
        var grp = cmd.groups[g];
        var optsIn = options.filter(function (o) { return (o.group || "main") === grp.id; });
        if (!optsIn.length) continue;
        groupsHtml += groupBlock(C.pick(grp.title), grp.desc ? C.pick(grp.desc) : "", optsIn).html;
      }
      var ungrouped = options.filter(function (o) {
        return !cmd.groups.some(function (grp) { return grp.id === (o.group || "main"); });
      });
      if (ungrouped.length) groupsHtml += groupBlock(tr("opts"), C.t("ref.optionsDesc"), ungrouped).html;
    } else {
      groupsHtml += groupBlock(tr("opts"), C.t("ref.optionsDesc"), options).html;
    }

    // 全局参数索引（避免在每个子命令里重复 4 份长描述）
    var globalIds = ["server", "token", "global-token", "json"];
    var globalLinks = "";
    for (var gi = 0; gi < globalIds.length; gi++) {
      var gid = globalIds[gi];
      var label = gid === "json" ? "--json" : "--" + gid + " &lt;…&gt;";
      globalLinks += '<a class="cmd-ref-link" href="#opt-global-' + gid + '"><code>' + label + "</code></a>";
    }
    groupsHtml += '<div class="arg-group" data-group-block="1"><h3>' + C.esc(tr("globalOpts")) + "</h3>"
      + '<p class="arg-group__desc">' + C.esc(tr("globalOptsNote")) + "</p>"
      + '<div class="related-links">' + globalLinks + "</div></div>";

    var examplesHtml = "";
    var examples = cmd.examples || [];
    for (var e = 0; e < examples.length; e++) {
      var ex = examples[e];
      examplesHtml += '<p><strong>' + C.esc(C.pick(ex.title)) + "</strong></p>";
      if (ex.note) examplesHtml += '<p class="arg-group__desc">' + C.esc(C.pick(ex.note)) + "</p>";
      examplesHtml += C.codeBlock(C.pick(ex.code) || ex.code, { title: ex.label || (cmd.name + ".sh"), lang: ex.lang || "bash" });
    }

    var badges = badgesHtml(cmd, true);
    if (cmd.badge) badges += '<span class="badge badge--neutral">' + C.esc(cmd.badge) + "</span>";

    var permText = cmd.perm ? C.pick(cmd.perm) : C.t("ref.anyToken");
    var html = '<section class="ref-command" id="cmd-' + C.esc(cmd.name) + '" data-cmd="' + C.esc(cmd.name) + '">'
      + '<div class="ref-command__head"><h2><span class="ns">ashell-cli</span> ' + C.esc(cmd.name)
      + ' <a class="anchor-link" href="#cmd-' + C.esc(cmd.name) + '" aria-label="Link to ' + C.esc(cmd.name) + '">¶</a></h2>'
      + '<div class="ref-command__badges">' + badges + "</div></div>"
      + '<p class="ref-command__summary">' + C.pick(cmd.summary) + "</p>"
      + (cmd.intro ? '<div class="cli-prose" style="margin-top:10px">' + C.pick(cmd.intro) + "</div>" : "")
      + '<div class="usage-box"><code>' + C.esc(cmd.usage) + '</code><button class="usage-box__btn js-copy" type="button">' + C.esc(C.t("copy")) + "</button></div>"
      + '<div class="ref-command__meta"><span><strong>' + C.esc(tr("perm")) + ":</strong> " + permText + "</span></div>";

    if (examples.length) {
      html += '<details class="ref-details" data-ref-details="examples"><summary>' + C.esc(tr("examples")) + "（" + examples.length + "）</summary>"
        + '<div class="ref-details__body">' + examplesHtml + "</div></details>";
    }

    var matchedBannerId = "matched-banner-" + cmd.name;
    html += '<p id="' + matchedBannerId + '" class="arg-group__desc" data-matched-banner="1" hidden>' + C.esc(tr("matchedOptions")) + "</p>";

    if (posHtml) {
      html += '<div class="arg-group" data-group-block="1"><h3>' + C.esc(tr("pos")) + "</h3>"
        + '<p class="arg-group__desc">' + C.esc(C.t("ref.positionalsDesc")) + "</p>" + posHtml + "</div>";
    }

    html += groupsHtml + "</section>";

    var headText = [
      cmd.name, plain(C.pick(cmd.summary)), plain(permText), cmd.badge || ""
    ].join(" ").toLowerCase();
    var allText = [
      headText, cmd.usage, posRecords.map(function (r) { return r.search; }).join(" "),
      optRecords.map(function (r) { return r.search; }).join(" "),
      plain(examplesHtml)
    ].join(" ");

    return { cmd: cmd, html: html, headText: headText, allText: allText, posCount: posItems.length, optCount: options.length };
  }

  function renderMcpTool(rawTool) {
    var view = rawTool.byVersion && rawTool.byVersion[C.getVersion()]
      ? Object.assign({}, rawTool, rawTool.byVersion[C.getVersion()])
      : rawTool;
    var tool = view;
    var rows = "";
    var params = tool.params || [];
    var searchParts = [tool.name, plain(C.pick(tool.summary)), tool.capability || ""];
    for (var i = 0; i < params.length; i++) {
      var p = params[i];
      var aliases = p.aliases || [];
      var nameHtml = "<code>" + C.esc(p.name) + "</code>";
      if (aliases.length) {
        nameHtml += '<div style="margin-top:4px;font-size:12px;color:var(--dim)">' + C.esc(C.t("ref.aliases")) + ": "
          + aliases.map(function (a) { return "<code>" + C.esc(a) + "</code>"; }).join(" ") + "</div>";
      }
      var reqHtml = p.required ? '<span class="badge badge--req">' + C.esc(tr("reqYes")) + "</span>" : '<span class="badge badge--neutral">' + C.esc(tr("optNo")) + "</span>";
      var defHtml = p.default !== undefined && p.default !== null ? "<code>" + C.esc(String(p.default)) + "</code>" : C.esc(tr("none"));
      var desc = C.pick(p.desc);
      rows += "<tr><td>" + nameHtml + "</td><td><code>" + C.esc(p.type || "string") + "</code></td><td>" + reqHtml + "</td><td>" + defHtml + "</td><td>" + desc + "</td></tr>";
      searchParts.push(p.name, aliases.join(" "), p.type || "", p.default != null ? String(p.default) : "", plain(desc));
      // 保留原始 view 引用供后续需要时使用
    }
    if (!params.length) {
      rows = '<tr><td colspan="5">' + C.esc(tr("noParams")) + "</td></tr>";
    }

    var badges = badgesHtml(tool, true);
    if (tool.capability) badges += '<span class="badge badge--type">' + C.esc(tool.capability) + "</span>";

    var linkHtml = "";
    if (tool.cli) {
      var cmdExists = D.commands.some(function (c) { return c.name === tool.cli && (C.getVersion() === "dev" || c.since !== "dev"); });
      if (cmdExists) linkHtml = '<a class="mcp-tool__link" href="#cmd-' + C.esc(tool.cli) + '">' + C.esc(tr("cliEq")) + "ashell-cli " + C.esc(tool.cli) + " →</a>";
    } else if (tool.mcpOnly) {
      linkHtml = '<span class="mcp-tool__link">' + C.esc(tr("mcpOnlyNote")) + "</span>";
    }

    var html = '<article class="mcp-tool" id="tool-' + C.esc(tool.name) + '" data-tool="' + C.esc(tool.name) + '">'
      + '<div class="mcp-tool__head"><h4><a href="#tool-' + C.esc(tool.name) + '">' + C.esc(tool.name) + '</a></h4><div class="ref-command__badges">' + badges + "</div></div>"
      + '<div class="mcp-tool__body"><p>' + C.pick(tool.summary) + "</p>"
      + '<div class="table-wrap"><table class="docs-table"><thead><tr><th>' + C.esc(tr("param")) + "</th><th>" + C.esc(tr("type")) + "</th><th>"
      + C.esc(tr("req")) + "</th><th>" + C.esc(tr("default")) + "</th><th>" + C.esc(tr("desc")) + "</th></tr></thead><tbody>"
      + rows + "</tbody></table></div>" + linkHtml + "</div></article>";

    return { tool: rawTool, html: html, search: searchParts.join(" ").toLowerCase() };
  }

  function groupBanner(group) {
    return '<div class="ref-group-banner" id="ref-group-' + C.esc(group.id) + '">' + C.esc(C.pick(group.title)) + "</div>";
  }

  function renderGlobalOptions() {
    var container = document.getElementById("globalOptionsBody");
    if (!container) return;
    var html = "";
    for (var i = 0; i < D.globalOptions.length; i++) {
      html += renderArg(D.globalOptions[i], { idPrefix: "opt-global-" }, false, i).html;
    }
    container.innerHTML = html;
  }

  function renderFilterChips() {
    var el = document.getElementById("refFilterChips");
    if (!el) return;
    var labels = l().groupLabels;
    var ids = ["all", "discover", "exec", "hosts-write", "sftp", "jobs", "integration"];
    var version = C.getVersion();
    var html = "";
    for (var i = 0; i < ids.length; i++) {
      var id = ids[i];
      if (version !== "dev" && (id === "hosts-write" || id === "sftp" || id === "jobs")) continue;
      html += '<button type="button" data-ref-group="' + id + '" class="' + (activeGroup === id ? "is-active" : "") + '">' + C.esc(labels[id] || id) + "</button>";
    }
    el.innerHTML = html;
  }

  function renderSidebar() {
    var el = document.getElementById("refSideCommandList");
    if (!el) return;
    var version = C.getVersion();
    var html = "";
    for (var g = 0; g < GROUPS.length; g++) {
      var grp = GROUPS[g];
      if (grp.since === "dev" && version !== "dev") continue;
      var cmds = D.commands.filter(function (c) { return c.group === grp.id && (version === "dev" || c.since !== "dev"); });
      if (!cmds.length) continue;
      html += '<li class="side-subgroup-label">' + C.esc(C.pick(grp.title)) + "</li>";
      for (var i = 0; i < cmds.length; i++) {
        var c = cmds[i];
        html += '<li><a href="#cmd-' + C.esc(c.name) + '" class="is-mono" data-ref-side="' + C.esc(c.name) + '">' + C.esc(c.name)
          + (c.since === "dev" ? '<span class="side-pill">' + C.esc(C.t("side.newBadge")) + "</span>" : "") + "</a></li>";
      }
    }
    el.innerHTML = html;
  }

  function render() {
    if (C.getVersion() !== "dev" && (activeGroup === "hosts-write" || activeGroup === "sftp" || activeGroup === "jobs")) {
      activeGroup = "all";
    }
    renderGlobalOptions();
    renderFilterChips();
    renderSidebar();

    var version = C.getVersion();
    records = [];
    toolRecords = [];

    var commandsContainer = document.getElementById("refCommandsContainer");
    if (commandsContainer) {
      var html = "";
      for (var g = 0; g < GROUPS.length; g++) {
        var grp = GROUPS[g];
        if (grp.since === "dev" && version !== "dev") continue;
        var cmds = D.commands.filter(function (c) { return c.group === grp.id && (version === "dev" || c.since !== "dev"); });
        if (!cmds.length) continue;
        html += groupBanner(grp);
        for (var i = 0; i < cmds.length; i++) {
          var r = renderCommand(cmds[i]);
          html += r.html;
          records.push(r);
        }
      }
      commandsContainer.innerHTML = html;
    }

    var mcpContainer = document.getElementById("mcpToolsList");
    if (mcpContainer) {
      var mh = "";
      for (var m = 0; m < D.mcpTools.length; m++) {
        var tool = D.mcpTools[m];
        if (tool.since === "dev" && version !== "dev") continue;
        var trData = renderMcpTool(tool);
        mh += trData.html;
        toolRecords.push(trData);
      }
      mcpContainer.innerHTML = mh;
    }

    var search = document.getElementById("refSearch");
    if (search && search.value !== query) search.value = query;

    applyFilter();
  }

  function applyFilter() {
    var q = query.trim().toLowerCase();
    var terms = q ? q.split(/\s+/).filter(Boolean) : [];
    function matches(text) {
      for (var i = 0; i < terms.length; i++) if (text.indexOf(terms[i]) === -1) return false;
      return true;
    }

    var visibleCount = 0;
    var container = document.getElementById("refCommandsContainer");
    if (!container) return;

    for (var i = 0; i < records.length; i++) {
      var r = records[i];
      var sec = document.getElementById("cmd-" + r.cmd.name);
      if (!sec) continue;
      var groupOk = activeGroup === "all" || r.cmd.group === activeGroup;
      var headOk = !terms.length || matches(r.headText);
      var allOk = !terms.length || matches(r.allText);
      var visible = groupOk && (headOk || allOk);

      sec.hidden = !visible;
      var items = sec.querySelectorAll(".arg-item");
      var groupBlocks = sec.querySelectorAll("[data-group-block]");
      var banner = sec.querySelector("[data-matched-banner]");

      for (var k = 0; k < items.length; k++) items[k].hidden = false;
      for (var gb = 0; gb < groupBlocks.length; gb++) groupBlocks[gb].hidden = false;
      if (banner) banner.hidden = true;

      var details = sec.querySelector("[data-ref-details]");

      if (visible && terms.length && !headOk) {
        var anyShown = false;
        for (var a = 0; a < items.length; a++) {
          var itemSearch = items[a].getAttribute("data-arg-search") || "";
          var ok = matches(itemSearch);
          items[a].hidden = !ok;
          if (ok) anyShown = true;
        }
        if (!anyShown) {
          // 命中的是示例代码等非参数文本，保留全部参数但展开示例
          if (details && plain(details.textContent).indexOf(terms[0]) !== -1) details.open = true;
        } else {
          if (banner) banner.hidden = false;
          for (var gb2 = 0; gb2 < groupBlocks.length; gb2++) {
            var blockItems = groupBlocks[gb2].querySelectorAll(".arg-item");
            if (!blockItems.length) continue;
            var blockAny = false;
            for (var bi = 0; bi < blockItems.length; bi++) if (!blockItems[bi].hidden) blockAny = true;
            groupBlocks[gb2].hidden = blockItems.length > 0 ? !blockAny : true;
          }
        }
      }

      if (visible) visibleCount++;
      var sideLink = document.querySelector("[data-ref-side='" + r.cmd.name + "']");
      if (sideLink) {
        var li = sideLink.closest("li");
        if (li) li.hidden = !visible;
      }
    }

    // 隐藏没有可见命令的分组分隔条
    var banners = container.querySelectorAll(".ref-group-banner");
    for (var b = 0; b < banners.length; b++) {
      var el = banners[b].nextElementSibling;
      var hasVisible = false;
      while (el && !el.classList.contains("ref-group-banner")) {
        if (el.classList.contains("ref-command") && !el.hidden) hasVisible = true;
        el = el.nextElementSibling;
      }
      banners[b].hidden = !hasVisible;
    }

    var visibleTools = 0;
    var mcpOkGroup = activeGroup === "all" || activeGroup === "integration";
    for (var t = 0; t < toolRecords.length; t++) {
      var trData = toolRecords[t];
      var tel = document.getElementById("tool-" + trData.tool.name);
      if (!tel) continue;
      var tv = mcpOkGroup && (!terms.length || matches(trData.search));
      tel.hidden = !tv;
      if (tv) visibleTools++;
    }

    var mcpSection = document.getElementById("mcp-tools");
    var showMcpSection = activeGroup === "all" || activeGroup === "integration";
    if (mcpSection) mcpSection.hidden = !showMcpSection || (terms.length > 0 && visibleTools === 0);

    var empty = document.getElementById("refEmpty");
    if (empty) empty.hidden = (visibleCount + visibleTools) > 0;

    var countEl = document.getElementById("refResultCount");
    if (countEl) {
      countEl.textContent = C.t("ref.shownCount")
        .replace("{n}", visibleCount)
        .replace("{total}", records.length)
        .replace("{tools}", visibleTools);
    }

    // 侧边分组标题若下面所有命令都隐藏则一并收起标签
    var sideList = document.getElementById("refSideCommandList");
    if (sideList) {
      var children = Array.prototype.slice.call(sideList.children);
      for (var s = 0; s < children.length; s++) {
        if (!children[s].classList.contains("side-subgroup-label")) continue;
        var next = children[s].nextElementSibling;
        var showLabel = false;
        while (next && !next.classList.contains("side-subgroup-label")) {
          if (!next.hidden) showLabel = true;
          next = next.nextElementSibling;
        }
        children[s].hidden = !showLabel;
      }
    }

    var tocSections = document.querySelectorAll("[data-toc-section]");
    for (var ts = 0; ts < tocSections.length; ts++) {
      if (!terms.length) { tocSections[ts].hidden = false; continue; }
      var text = plain(tocSections[ts].textContent);
      tocSections[ts].hidden = !matches(text);
    }
    var expandBtn = document.getElementById("refExpandBtn");
    if (expandBtn) expandBtn.textContent = allOpen ? C.t("ref.collapseAll") : C.t("ref.expandAll");
    scheduleTocRefresh();
  }

  var tocRefreshQueued = false;
  function scheduleTocRefresh() {
    if (tocRefreshQueued) return;
    tocRefreshQueued = true;
    requestAnimationFrame(function () {
      tocRefreshQueued = false;
      C.refreshToc();
    });
  }

  function toc() {
    var lang = C.getLang();
    var version = C.getVersion();
    var out = [];
    var globalSec = document.getElementById("global-options");
    if (!globalSec || !globalSec.hidden) {
      out.push({ id: "global-options", label: lang === "en" ? "Global options" : "全局参数" });
    }
    for (var g = 0; g < GROUPS.length; g++) {
      var grp = GROUPS[g];
      if (grp.since === "dev" && version !== "dev") continue;
      if (activeGroup !== "all" && activeGroup !== grp.id) continue;
      var banner = document.getElementById("ref-group-" + grp.id);
      if (banner && banner.hidden) continue;
      out.push({ id: "ref-group-" + grp.id, label: C.pick(grp.title) });
      for (var c = 0; c < D.commands.length; c++) {
        var cmd = D.commands[c];
        if (cmd.group !== grp.id || (cmd.since === "dev" && version !== "dev")) continue;
        var sec = document.getElementById("cmd-" + cmd.name);
        if (sec && sec.hidden) continue;
        out.push({ id: "cmd-" + cmd.name, label: cmd.name, mono: true, sub: true });
      }
    }
    var mcpSec = document.getElementById("mcp-tools");
    if (mcpSec && !mcpSec.hidden) {
      out.push({ id: "mcp-tools", label: lang === "en" ? "MCP tools reference" : "MCP 工具参考" });
    }
    var exitSec = document.getElementById("exit-codes");
    if (exitSec && !exitSec.hidden) {
      out.push({ id: "exit-codes", label: lang === "en" ? "Exit codes & JSON" : "退出码与 JSON 输出" });
    }
    return out;
  }

  function bindReferenceEvents() {
    var search = document.getElementById("refSearch");
    if (search) {
      search.addEventListener("input", function (e) {
        query = e.target.value;
        applyFilter();
      });
    }
    var clearBtn = document.getElementById("refClearBtn");
    if (clearBtn) clearBtn.addEventListener("click", function () {
      query = "";
      if (search) { search.value = ""; search.focus(); }
      applyFilter();
    });

    document.addEventListener("click", function (e) {
      var chip = e.target.closest("[data-ref-group]");
      if (chip) {
        activeGroup = chip.getAttribute("data-ref-group");
        renderFilterChips();
        applyFilter();
        return;
      }
      if (e.target.closest("#refExpandBtn")) {
        allOpen = !allOpen;
        applyFilter();
        var boxes = document.querySelectorAll('.ref-command:not([hidden]) [data-ref-details]');
        for (var i = 0; i < boxes.length; i++) boxes[i].open = allOpen;
      }
    });

  }

  C.init({ render: render, toc: toc });
  bindReferenceEvents();
})();
