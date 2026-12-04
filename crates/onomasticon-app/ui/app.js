(() => {
  const invoke = window.__TAURI__.core.invoke;

  const CATEGORIES = [
    { id: "MaleName", label: "Имена М", full: "Мужские имена" },
    { id: "FemaleName", label: "Имена Ж", full: "Женские имена" },
    { id: "Surname", label: "Фамилии", full: "Фамилии / Кланы" },
    { id: "Settlement", label: "Города", full: "Города / Поселения" },
    { id: "Hydrology", label: "Реки", full: "Реки / Водоёмы" },
    { id: "Region", label: "Горы", full: "Горы / Регионы" },
  ];

  const FLAVOR_LABELS = {
    Slavic: "Славянский",
    Eastern: "Восточный",
    Western: "Западный",
    Nordic: "Северный",
    Steppe: "Степной",
    Mediterranean: "Античный",
    HighFantasy: "Эльфийский",
    Dwarven: "Подгорный",
    Grimdark: "Тёмное фэнтези",
    Arcane: "Магический",
    Auto: "Авто (своя система)",
  };

  const state = {
    mode: "quick", // "quick" | "pro"
    project: null,
    // Quick Mode state
    quickFlavor: "Slavic",
    quickCreativity: 0.40,
    quickCount: 12,
    quickExoticBoost: false,
    placeSubkind: "All",
    quickResolvedLabel: "Славянский",
    quickExamplesTimer: null,
    quickColumns: {
      MaleName: [],
      FemaleName: [],
      Surname: [],
      Settlement: [],
    },
    // PRO Mode state
    selectedFamilyId: null,
    selectedLanguageId: null,
    activeCategory: "Settlement",
    generatedItems: [],
    lastSeed: null,
    analysis: null,
    saveTimer: null,
  };

  const el = (id) => document.getElementById(id);

  function setStatus(msg, isError = false) {
    const node = el("status-message");
    node.textContent = msg;
    node.style.color = isError ? "#f3a1a1" : "#e8edf5";
  }

  function setFileStatus(path) {
    el("status-file").textContent = path || "Локальный режим без интернета";
  }

  function currentLanguage() {
    if (!state.project || !state.selectedLanguageId) return null;
    return state.project.languages.find((l) => l.id === state.selectedLanguageId) || null;
  }

  function isFavorited(item) {
    if (!state.project?.canon) return false;
    return state.project.canon.some(
      (c) => c.name === item.name && c.category === item.category
    );
  }

  function openModal({ title, description = "", initialValue = "", inputVisible = true }) {
    return new Promise((resolve) => {
      const backdrop = el("modal-backdrop");
      const input = el("modal-input");
      el("modal-title").textContent = title;
      el("modal-desc").textContent = description;
      input.classList.toggle("hidden", !inputVisible);
      input.value = initialValue;
      backdrop.classList.remove("hidden");

      if (inputVisible) {
        input.focus();
        input.select();
      }

      const cleanup = (result) => {
        backdrop.classList.add("hidden");
        el("modal-confirm").removeEventListener("click", onConfirm);
        el("modal-cancel").removeEventListener("click", onCancel);
        input.removeEventListener("keydown", onKey);
        resolve(result);
      };

      const onConfirm = () => cleanup(inputVisible ? input.value : true);
      const onCancel = () => cleanup(null);
      const onKey = (ev) => {
        if (ev.key === "Enter") onConfirm();
        if (ev.key === "Escape") onCancel();
      };

      el("modal-confirm").addEventListener("click", onConfirm);
      el("modal-cancel").addEventListener("click", onCancel);
      input.addEventListener("keydown", onKey);
    });
  }

  async function init() {
    renderCategoryTabs();
    bindEvents();
    const dto = await invoke("get_state");
    applyProjectDto(dto);
    await runQuickSuite();
  }

  function applyProjectDto(dto) {
    state.project = dto.project;
    setFileStatus(dto.current_file);
    el("project-name-input").value = state.project.name || "";

    if (
      !state.selectedLanguageId ||
      !state.project.languages.some((l) => l.id === state.selectedLanguageId)
    ) {
      state.selectedLanguageId = state.project.languages[0]?.id || null;
    }
    const lang = currentLanguage();
    state.selectedFamilyId = lang ? lang.family_id : state.project.families[0]?.id || null;

    renderWorldTree();
    renderLab();
    renderCanon();
  }

  // =========================================================================
  // QUICK MODE LOGIC
  // =========================================================================

  async function runQuickSuite() {
    try {
      const examples = el("quick-examples").value;
      const suite = await invoke("generate_flavor_suite", {
        examples,
        flavor: state.quickFlavor,
        creativity: state.quickCreativity,
        count: state.quickCount,
        placeSubkind: state.placeSubkind,
        exoticBoost: state.quickExoticBoost,
        seed: null,
      });

      state.quickColumns.MaleName = suite.male_names;
      state.quickColumns.FemaleName = suite.female_names;
      state.quickColumns.Surname = suite.surnames;
      state.quickColumns.Settlement = suite.places;

      const resolvedName = FLAVOR_LABELS[suite.resolved_flavor] || suite.resolved_flavor;
      state.quickResolvedLabel = resolvedName;
      const scriptName = suite.detected_script === "Latin" ? "Латиница" : "Кириллица";
      el("quick-resolved-hint").textContent = `Оттенок: ${resolvedName} • ${scriptName}`;

      renderAllQuickColumns();
      setStatus(`Подобрано по оттенку «${resolvedName}» (${scriptName})`);
    } catch (err) {
      setStatus(String(err), true);
    }
  }

  async function regenerateQuickColumn(colKey) {
    try {
      const existing = (state.quickColumns[colKey] || []).map((i) => i.name);
      const items = await invoke("regenerate_flavor_column", {
        examples: el("quick-examples").value,
        flavor: state.quickFlavor,
        creativity: state.quickCreativity,
        count: state.quickCount,
        category: colKey,
        placeSubkind: state.placeSubkind,
        exoticBoost: state.quickExoticBoost,
        exclude: existing,
      });
      state.quickColumns[colKey] = items;
      renderQuickColumn(colKey);
    } catch (err) {
      setStatus(String(err), true);
    }
  }

  async function regenerateQuickSingle(colKey, idx) {
    try {
      const list = state.quickColumns[colKey] || [];
      const exclude = list.map((i) => i.name);
      const [replacement] = await invoke("regenerate_flavor_column", {
        examples: el("quick-examples").value,
        flavor: state.quickFlavor,
        creativity: state.quickCreativity,
        count: 1,
        category: colKey,
        placeSubkind: state.placeSubkind,
        exoticBoost: state.quickExoticBoost,
        exclude,
      });
      if (replacement) {
        list[idx] = replacement;
        renderQuickColumn(colKey);
      }
    } catch (err) {
      setStatus(String(err), true);
    }
  }

  function renderAllQuickColumns() {
    renderQuickColumn("MaleName");
    renderQuickColumn("FemaleName");
    renderQuickColumn("Surname");
    renderQuickColumn("Settlement");
  }

  function renderQuickColumn(colKey) {
    const container = el(`col-list-${colKey}`);
    if (!container) return;
    container.innerHTML = "";
    const items = state.quickColumns[colKey] || [];

    items.forEach((item, idx) => {
      const fav = isFavorited(item);
      const isUnisex = item.gender_tag === "унисекс";
      const safeCol = escapeHtml(colKey);
      const row = document.createElement("div");
      row.className = "quick-item-row";
      row.innerHTML = `
        <div class="quick-item-top">
          <span class="quick-item-name" data-col="${safeCol}" data-idx="${idx}" title="Нажмите, чтобы скопировать">${escapeHtml(item.name)}</span>
          ${isUnisex ? '<span class="unisex-badge" title="Подходит и для мужчин, и для женщин">⚥ общ.</span>' : ""}
          <div class="quick-item-actions">
            <button class="icon-btn quick-reroll" data-col="${safeCol}" data-idx="${idx}" title="Заменить вариант">↻</button>
            <button class="icon-btn quick-fav ${fav ? "fav-active" : ""}" data-col="${safeCol}" data-idx="${idx}" title="${fav ? "Убрать из избранного" : "В избранное"}">${fav ? "★" : "☆"}</button>
          </div>
        </div>
        ${item.meaning ? `<div class="quick-item-meaning">${escapeHtml(item.meaning)}</div>` : ""}
      `;
      container.appendChild(row);
    });
  }

  // =========================================================================
  // PRO MODE & FAVORITES DRAWER
  // =========================================================================

  function switchMode(mode) {
    state.mode = mode;
    document.querySelectorAll(".mode-btn").forEach((b) => {
      b.classList.toggle("active", b.dataset.mode === mode);
    });
    el("quick-view").classList.toggle("hidden", mode !== "quick");
    el("pro-view").classList.toggle("hidden", mode !== "pro");
    el("pro-file-actions").classList.toggle("hidden", mode !== "pro");

    if (mode === "pro") {
      refreshAnalysis();
      if (state.generatedItems.length === 0) {
        runGeneration();
      }
    }
  }

  function toggleDrawer(open) {
    const show = open ?? el("favorites-drawer").classList.contains("hidden");
    el("favorites-drawer").classList.toggle("hidden", !show);
    el("drawer-backdrop").classList.toggle("hidden", !show);
  }

  function renderCategoryTabs() {
    const tabs = el("category-tabs");
    const filterSel = el("canon-filter-cat");
    tabs.innerHTML = "";
    filterSel.innerHTML = '<option value="ALL">Все категории</option>';

    for (const cat of CATEGORIES) {
      const btn = document.createElement("button");
      btn.className = "cat-btn" + (cat.id === state.activeCategory ? " active" : "");
      btn.textContent = cat.label;
      btn.dataset.cat = cat.id;
      tabs.appendChild(btn);

      const opt = document.createElement("option");
      opt.value = cat.id;
      opt.textContent = cat.full;
      filterSel.appendChild(opt);
    }
  }

  function renderWorldTree() {
    const container = el("world-tree");
    container.innerHTML = "";
    if (!state.project) return;

    for (const fam of state.project.families) {
      const famBlock = document.createElement("div");
      famBlock.className = "tree-family";

      const famRow = document.createElement("div");
      famRow.className =
        "tree-item family-row" +
        (state.selectedFamilyId === fam.id && !state.selectedLanguageId ? " selected" : "");
      famRow.dataset.familyId = fam.id;
      famRow.innerHTML = `<span>${escapeHtml(fam.name)}</span><span class="tree-tag">семья</span>`;
      famBlock.appendChild(famRow);

      const famLangs = state.project.languages.filter((l) => l.family_id === fam.id);
      const bases = famLangs.filter((l) => !l.parent_id);
      const dialectsByParent = new Map();
      for (const l of famLangs) {
        if (l.parent_id) {
          if (!dialectsByParent.has(l.parent_id)) dialectsByParent.set(l.parent_id, []);
          dialectsByParent.get(l.parent_id).push(l);
        }
      }

      const appendNodeAndChildren = (node, depth) => {
        const row = document.createElement("div");
        const kindClass = depth === 0 ? "lang-row" : "dialect-row";
        row.className =
          `tree-item ${kindClass}` + (state.selectedLanguageId === node.id ? " selected" : "");
        row.dataset.languageId = node.id;
        row.dataset.familyId = node.family_id;
        const badge = depth === 0 ? "праязык" : "диалект";
        row.innerHTML = `<span>${escapeHtml(node.name)}</span><span class="tree-tag">${badge}</span>`;
        famBlock.appendChild(row);

        const kids = dialectsByParent.get(node.id) || [];
        for (const kid of kids) {
          appendNodeAndChildren(kid, depth + 1);
        }
      };

      for (const base of bases) {
        appendNodeAndChildren(base, 0);
      }
      for (const l of famLangs) {
        if (l.parent_id && !famLangs.some((p) => p.id === l.parent_id)) {
          appendNodeAndChildren(l, 1);
        }
      }

      container.appendChild(famBlock);
    }
  }

  function renderLab() {
    const lang = currentLanguage();
    el("lab-empty").classList.toggle("hidden", !!lang);
    el("lab-content").classList.toggle("hidden", !lang);
    if (!lang) return;

    el("lang-name-input").value = lang.name;
    el("lang-desc-input").value = lang.description || "";

    const parent = lang.parent_id
      ? state.project.languages.find((l) => l.id === lang.parent_id)
      : null;

    const badge = el("lang-type-badge");
    const inheritWrap = el("inherit-corpus-wrap");
    if (parent) {
      badge.textContent = `Диалект от: ${parent.name}`;
      inheritWrap.classList.remove("hidden");
      el("lang-inherit-corpus").checked = !!lang.inherit_parent_corpus;
    } else {
      badge.textContent = "Базовый язык";
      inheritWrap.classList.add("hidden");
    }

    el("corpus-textarea").value = (lang.corpus || []).join("\n");
    el("corpus-count-label").textContent = `${(lang.corpus || []).length} в узле`;

    const gc = lang.generation_config;
    el("gen-count").value = gc.count;
    el("gen-min-len").value = gc.min_length ?? "";
    el("gen-max-len").value = gc.max_length ?? "";
    el("gen-order").value = gc.markov_order || "Auto";
    el("gen-temp").value = gc.temperature;
    el("gen-temp-val").textContent = Number(gc.temperature).toFixed(2);
    el("gen-seed").value = gc.seed ?? "";
    el("gen-max-cc").value = gc.phonotactics.max_consonant_cluster;
    el("gen-max-vv").value = gc.phonotactics.max_vowel_cluster;
    el("gen-allow-corpus-clusters").checked = !!gc.phonotactics.allow_corpus_clusters;
    el("gen-forbid-corpus-dup").checked = !!gc.phonotactics.forbid_corpus_duplicates;

    const alpha = lang.alphabet;
    el("alpha-vowels").value = alpha.vowels;
    el("alpha-consonants").value = alpha.consonants;
    el("alpha-sonorants").value = alpha.sonorants;
    el("alpha-voiced").value = alpha.voiced;
    el("alpha-voiceless").value = alpha.voiceless;
    el("alpha-modifiers").value = alpha.modifiers;

    renderRulesList(lang);
    renderMorphologyCards(lang);
  }

  function renderRulesList(lang) {
    const list = el("rules-list");
    list.innerHTML = "";
    const rules = lang.sound_changes?.rules || [];
    if (rules.length === 0) {
      list.innerHTML = '<div class="muted">Правила звуковых сдвигов пока не добавлены.</div>';
      return;
    }

    rules.forEach((rule, idx) => {
      const row = document.createElement("div");
      row.className = "rule-row";
      const ctxStr =
        rule.left_context || rule.right_context
          ? ` / ${rule.left_context || ""}_${rule.right_context || ""}`
          : "";
      const notation = `${rule.from} -> ${rule.to || "∅"}${ctxStr}`;

      row.innerHTML = `
        <div class="rule-main">
          <input type="checkbox" class="rule-toggle" data-idx="${idx}" ${rule.enabled ? "checked" : ""} />
          <span class="rule-code">${escapeHtml(notation)}</span>
          <span class="muted">${escapeHtml(rule.name !== notation ? rule.name : "")}</span>
        </div>
        <div class="rule-controls">
          <button class="btn btn-xs btn-ghost rule-up" data-idx="${idx}" title="Выше">↑</button>
          <button class="btn btn-xs btn-ghost rule-down" data-idx="${idx}" title="Ниже">↓</button>
          <button class="btn btn-xs btn-danger rule-del" data-idx="${idx}" title="Удалить">×</button>
        </div>
      `;
      list.appendChild(row);
    });
  }

  function renderMorphologyCards(lang) {
    el("morph-avoid-double").checked = !!lang.morphology.avoid_double_letters;
    el("morph-smooth-hiatus").checked = !!lang.morphology.smooth_vowel_hiatus;

    const container = el("morphology-cards");
    container.innerHTML = "";

    for (const cat of CATEGORIES) {
      let cfg = lang.morphology.categories.find((c) => c.category === cat.id);
      if (!cfg) {
        cfg = {
          category: cat.id,
          prefix_probability: 0,
          suffix_probability: 0,
          connecting_vowel: null,
          prefixes: [],
          suffixes: [],
        };
        lang.morphology.categories.push(cfg);
      }

      const safeCat = escapeHtml(cat.id);
      const card = document.createElement("div");
      card.className = "morph-card";
      card.dataset.cat = cat.id;
      card.innerHTML = `
        <div class="morph-card-title">${escapeHtml(cat.full)}</div>
        <div class="field">
          <label>Приставки (через запятую)</label>
          <input type="text" class="morph-prefixes" data-cat="${safeCat}" value="${escapeHtml((cfg.prefixes || []).join(", "))}" />
        </div>
        <div class="field">
          <label>Вероятность приставки: <span class="pref-val">${Math.round((cfg.prefix_probability || 0) * 100)}%</span></label>
          <input type="range" class="morph-pref-prob" data-cat="${safeCat}" min="0" max="1" step="0.05" value="${cfg.prefix_probability || 0}" />
        </div>
        <div class="field">
          <label>Суффиксы / форманты</label>
          <input type="text" class="morph-suffixes" data-cat="${safeCat}" value="${escapeHtml((cfg.suffixes || []).join(", "))}" />
        </div>
        <div class="grid-2">
          <div class="field">
            <label>Вероятность суф.: <span class="suf-val">${Math.round((cfg.suffix_probability || 0) * 100)}%</span></label>
            <input type="range" class="morph-suf-prob" data-cat="${safeCat}" min="0" max="1" step="0.05" value="${cfg.suffix_probability || 0}" />
          </div>
          <div class="field">
            <label>Соединит. гласная</label>
            <input type="text" maxlength="2" class="morph-conn" data-cat="${safeCat}" placeholder="о" value="${escapeHtml(cfg.connecting_vowel || "")}" />
          </div>
        </div>
      `;
      container.appendChild(card);
    }
  }

  async function refreshAnalysis() {
    const lang = currentLanguage();
    if (!lang) return;
    try {
      const summary = await invoke("analyze_language", { languageId: lang.id });
      renderAnalysis(summary);
    } catch (err) {
      el("phonetic-summary").textContent = `Ошибка анализа: ${err}`;
      el("shift-preview-table").innerHTML = "";
    }
  }

  function renderAnalysis(summary) {
    state.analysis = summary;
    const ls = summary.length_stats;
    const cvTop = (summary.top_cv_patterns || [])
      .slice(0, 4)
      .map(([p, c]) => `${p}(${c})`)
      .join(", ");

    el("phonetic-summary").innerHTML = `
      <span>Корпус: <strong>${summary.effective_corpus_count}</strong> слов</span>
      <span>Длина: <strong>${ls.min_chars}–${ls.max_chars}</strong> (мед. <strong>${ls.median_chars.toFixed(1)}</strong>)</span>
      <span>Слоги: <strong>${ls.min_syllables}–${ls.max_syllables}</strong></span>
      <span>CV: <strong>${escapeHtml(cvTop || "—")}</strong></span>
    `;

    const preview = el("shift-preview-table");
    preview.innerHTML = "";
    for (const [orig, shifted] of summary.shift_preview || []) {
      const cell = document.createElement("div");
      cell.className = "shift-pair";
      const changed = orig !== shifted;
      cell.innerHTML = `
        <span class="muted">${escapeHtml(orig)}</span>
        <span>→</span>
        <span class="${changed ? "changed" : ""}">${escapeHtml(shifted)}</span>
      `;
      preview.appendChild(cell);
    }
  }

  function syncLanguageFromDom() {
    const lang = currentLanguage();
    if (!lang) return null;

    lang.name = el("lang-name-input").value.trim() || "Безымянный язык";
    lang.description = el("lang-desc-input").value;
    lang.inherit_parent_corpus = el("lang-inherit-corpus").checked;

    const rawCorpus = el("corpus-textarea").value;
    lang.corpus = rawCorpus
      .split(/[\n\r,;]+/)
      .map((s) => s.trim())
      .filter((s) => s.length > 0);
    el("corpus-count-label").textContent = `${lang.corpus.length} в узле`;

    const gc = lang.generation_config;
    const clampInt = (raw, minVal, maxVal, fallback) => {
      const n = parseInt(raw, 10);
      return Number.isFinite(n) ? Math.max(minVal, Math.min(maxVal, n)) : fallback;
    };
    const clampLen = (raw) => clampInt(raw, 2, 64, null);

    gc.count = clampInt(el("gen-count").value, 1, 200, 16);
    const minLenRaw = el("gen-min-len").value.trim();
    const maxLenRaw = el("gen-max-len").value.trim();
    const seedRaw = el("gen-seed").value.trim();
    // Clamp to the same bounds the core enforces (MIN_WORD_LENGTH..=MAX_WORD_LENGTH);
    // the <input max> attribute alone does not stop typed values.
    gc.min_length = minLenRaw ? clampLen(minLenRaw) : null;
    gc.max_length = maxLenRaw ? clampLen(maxLenRaw) : null;
    gc.markov_order = el("gen-order").value;
    const parsedTemp = parseFloat(el("gen-temp").value);
    gc.temperature = Number.isFinite(parsedTemp) ? Math.max(0.15, Math.min(2.5, parsedTemp)) : 1.0;
    el("gen-temp-val").textContent = gc.temperature.toFixed(2);
    const parsedSeed = seedRaw !== "" ? parseInt(seedRaw, 10) : NaN;
    gc.seed = Number.isFinite(parsedSeed) && parsedSeed >= 0 ? parsedSeed : null;
    gc.phonotactics.max_consonant_cluster = clampInt(el("gen-max-cc").value, 1, 6, 2);
    gc.phonotactics.max_vowel_cluster = clampInt(el("gen-max-vv").value, 1, 6, 2);
    gc.phonotactics.allow_corpus_clusters = el("gen-allow-corpus-clusters").checked;
    gc.phonotactics.forbid_corpus_duplicates = el("gen-forbid-corpus-dup").checked;

    lang.alphabet = {
      vowels: el("alpha-vowels").value,
      consonants: el("alpha-consonants").value,
      sonorants: el("alpha-sonorants").value,
      voiced: el("alpha-voiced").value,
      voiceless: el("alpha-voiceless").value,
      modifiers: el("alpha-modifiers").value,
    };

    lang.morphology.avoid_double_letters = el("morph-avoid-double").checked;
    lang.morphology.smooth_vowel_hiatus = el("morph-smooth-hiatus").checked;

    return lang;
  }

  function scheduleSaveLanguage(delayMs = 220) {
    clearTimeout(state.saveTimer);
    state.saveTimer = setTimeout(() => {
      flushLanguageUpdate();
    }, delayMs);
  }

  async function flushLanguageUpdate() {
    clearTimeout(state.saveTimer);
    const lang = syncLanguageFromDom();
    if (!lang) return;
    try {
      const summary = await invoke("update_language", { language: lang });
      renderWorldTree();
      renderAnalysis(summary);
      setStatus(`Сохранены настройки «${lang.name}»`);
    } catch (err) {
      setStatus(String(err), true);
    }
  }

  async function runGeneration() {
    const lang = currentLanguage();
    if (!lang) return;
    await flushLanguageUpdate();

    try {
      const seedRaw = el("gen-seed").value.trim();
      const overrideSeed = seedRaw !== "" ? parseInt(seedRaw, 10) : null;
      const batch = await invoke("generate_names", {
        languageId: lang.id,
        category: state.activeCategory,
        overrideSeed,
      });
      state.generatedItems = batch.items;
      state.lastSeed = batch.seed_used;
      renderResults();
      setStatus(`Сгенерировано ${batch.items.length} вариантов (seed: ${batch.seed_used})`);
    } catch (err) {
      state.generatedItems = [];
      renderResults();
      el("results-meta").textContent = `Ошибка: ${err}`;
      setStatus(String(err), true);
    }
  }

  function renderResults() {
    const list = el("results-list");
    list.innerHTML = "";
    const catObj = CATEGORIES.find((c) => c.id === state.activeCategory);
    el("results-meta").textContent =
      state.generatedItems.length > 0
        ? `${catObj?.full || ""} • ${state.generatedItems.length} шт. • seed ${state.lastSeed}`
        : "Нет сгенерированных вариантов";

    state.generatedItems.forEach((item, idx) => {
      const row = document.createElement("div");
      row.className = "result-row";
      row.innerHTML = `
        <div>
          <div>
            <span class="result-name">${escapeHtml(item.name)}</span>
            <span class="result-root">[${escapeHtml(item.root)}]</span>
          </div>
          ${item.meaning ? `<div class="result-meaning">${escapeHtml(item.meaning)}</div>` : ""}
        </div>
        <div class="row-actions">
          <button class="btn btn-xs btn-ghost res-reroll" data-idx="${idx}" title="Заменить это слово">↻</button>
          <button class="btn btn-xs btn-secondary res-canon" data-idx="${idx}" title="Добавить в избранное">★</button>
        </div>
      `;
      list.appendChild(row);
    });
  }

  function renderCanon() {
    if (!state.project) return;
    const total = state.project.canon.length;
    el("favorites-count-badge").textContent = String(total);
    el("canon-title").textContent = `Избранное и Канон (${total})`;

    const catFilter = el("canon-filter-cat").value;
    const query = el("canon-search").value.trim().toLowerCase();

    const filtered = state.project.canon.filter((entry) => {
      if (catFilter !== "ALL" && entry.category !== catFilter) return false;
      if (query) {
        const hay = `${entry.name} ${entry.root} ${entry.language_name} ${entry.notes}`.toLowerCase();
        if (!hay.includes(query)) return false;
      }
      return true;
    });

    const list = el("canon-list");
    list.innerHTML = "";

    if (filtered.length === 0) {
      list.innerHTML = '<div class="muted">Список пока пуст. Нажимайте ☆ рядом с понравившимися вариантами.</div>';
      return;
    }

    for (const entry of filtered) {
      const catObj = CATEGORIES.find((c) => c.id === entry.category);
      const row = document.createElement("div");
      row.className = "canon-row";
      row.innerHTML = `
        <div>
          <div class="result-name">${escapeHtml(entry.name)}</div>
          ${entry.meaning ? `<div class="canon-meaning">${escapeHtml(entry.meaning)}</div>` : ""}
          <div class="canon-sub">${escapeHtml(catObj?.label || entry.category)} • ${escapeHtml(entry.language_name)}${entry.notes ? " — " + escapeHtml(entry.notes) : ""}</div>
        </div>
        <button class="btn btn-xs btn-ghost canon-del" data-id="${escapeHtml(entry.id)}" title="Удалить">×</button>
      `;
      list.appendChild(row);
    }
  }

  // =========================================================================
  // EVENT BINDING
  // =========================================================================

  function bindEvents() {
    // Mode Switch
    el("mode-switch").addEventListener("click", (ev) => {
      const btn = ev.target.closest(".mode-btn");
      if (btn) switchMode(btn.dataset.mode);
    });

    // Favorites Drawer
    el("btn-toggle-favorites").addEventListener("click", () => toggleDrawer(true));
    el("btn-close-drawer").addEventListener("click", () => toggleDrawer(false));
    el("drawer-backdrop").addEventListener("click", () => toggleDrawer(false));

    // Quick Mode: Sample presets
    el("quick-sample-chips").addEventListener("click", async (ev) => {
      const chip = ev.target.closest(".chip");
      if (!chip) return;
      el("quick-examples").value = chip.dataset.sample || "";
      if (chip.dataset.flavor) {
        state.quickFlavor = chip.dataset.flavor;
        document.querySelectorAll(".flavor-pill").forEach((p) => {
          p.classList.toggle("active", p.dataset.flavor === state.quickFlavor);
        });
      }
      await runQuickSuite();
    });

    // Quick Mode: Flavor selection
    el("flavor-grid").addEventListener("click", async (ev) => {
      const pill = ev.target.closest(".flavor-pill");
      if (!pill) return;
      state.quickFlavor = pill.dataset.flavor;
      document.querySelectorAll(".flavor-pill").forEach((p) => {
        p.classList.toggle("active", p === pill);
      });
      await runQuickSuite();
    });

    // Quick Mode: Creativity, count & live examples typing debounce
    el("quick-creativity").addEventListener("input", () => {
      state.quickCreativity = parseFloat(el("quick-creativity").value);
      el("quick-creativity-val").textContent = `${Math.round(state.quickCreativity * 100)}%`;
    });

    el("quick-creativity").addEventListener("change", () => runQuickSuite());

    el("quick-exotic-boost").addEventListener("change", () => {
      state.quickExoticBoost = el("quick-exotic-boost").checked;
      runQuickSuite();
    });

    el("quick-examples").addEventListener("input", () => {
      clearTimeout(state.quickExamplesTimer);
      state.quickExamplesTimer = setTimeout(() => {
        runQuickSuite();
      }, 380);
    });

    el("quick-count").addEventListener("change", async () => {
      state.quickCount = parseInt(el("quick-count").value, 10);
      await runQuickSuite();
    });

    el("btn-quick-generate").addEventListener("click", () => runQuickSuite());

    el("quick-examples").addEventListener("keydown", (ev) => {
      if ((ev.metaKey || ev.ctrlKey) && ev.key === "Enter") {
        ev.preventDefault();
        runQuickSuite();
      }
    });

    // Quick Mode: Place subkind filter
    el("place-subkind-filters").addEventListener("click", async (ev) => {
      const pill = ev.target.closest(".mini-pill");
      if (!pill) return;
      state.placeSubkind = pill.dataset.place;
      document.querySelectorAll("#place-subkind-filters .mini-pill").forEach((p) => {
        p.classList.toggle("active", p === pill);
      });
      await regenerateQuickColumn("Settlement");
    });

    // Quick Mode: Column refresh & per-item copy/reroll/favorite
    el("quick-view").addEventListener("click", async (ev) => {
      const refreshBtn = ev.target.closest(".col-refresh");
      if (refreshBtn) {
        await regenerateQuickColumn(refreshBtn.dataset.col);
        return;
      }

      const rerollBtn = ev.target.closest(".quick-reroll");
      if (rerollBtn) {
        await regenerateQuickSingle(rerollBtn.dataset.col, parseInt(rerollBtn.dataset.idx, 10));
        return;
      }

      const favBtn = ev.target.closest(".quick-fav");
      if (favBtn) {
        const col = favBtn.dataset.col;
        const idx = parseInt(favBtn.dataset.idx, 10);
        const item = state.quickColumns[col]?.[idx];
        if (!item) return;
        state.project.canon = await invoke("toggle_favorite", {
          item,
          flavorLabel: state.quickResolvedLabel,
        });
        renderQuickColumn(col);
        renderCanon();
        setStatus(
          isFavorited(item)
            ? `«${item.name}» добавлено в избранное`
            : `«${item.name}» убрано из избранного`
        );
        return;
      }

      const nameSpan = ev.target.closest(".quick-item-name");
      if (nameSpan) {
        const text = nameSpan.textContent;
        try {
          await navigator.clipboard.writeText(text);
          setStatus(`Скопировано в буфер: «${text}»`);
        } catch {
          setStatus(`Выбрано: «${text}»`);
        }
      }
    });

    // PRO Mode: Project metadata & file actions
    el("project-name-input").addEventListener("input", async () => {
      if (!state.project) return;
      state.project.name = el("project-name-input").value;
      await invoke("update_project_meta", {
        name: state.project.name,
        description: state.project.description || "",
      });
    });

    el("btn-new-starter").addEventListener("click", async () => {
      const dto = await invoke("new_project", { useStarter: true });
      state.selectedLanguageId = null;
      applyProjectDto(dto);
      await runGeneration();
      setStatus("Загружен стартовый проект");
    });

    el("btn-new-empty").addEventListener("click", async () => {
      const dto = await invoke("new_project", { useStarter: false });
      state.selectedLanguageId = null;
      applyProjectDto(dto);
      await runGeneration();
      setStatus("Создан новый проект");
    });

    el("btn-open-project").addEventListener("click", async () => {
      try {
        const dto = await invoke("open_project_dialog");
        if (dto) {
          state.selectedLanguageId = null;
          applyProjectDto(dto);
          await runGeneration();
          setStatus("Проект загружен");
        }
      } catch (err) {
        setStatus(String(err), true);
      }
    });

    el("btn-save-json").addEventListener("click", async () => {
      await flushLanguageUpdate();
      try {
        const savedPath = await invoke("save_project_dialog", { preferredFormat: "json" });
        if (savedPath) {
          setFileStatus(savedPath);
          setStatus(`Проект сохранён в ${savedPath}`);
        }
      } catch (err) {
        setStatus(String(err), true);
      }
    });

    el("btn-save-toml").addEventListener("click", async () => {
      await flushLanguageUpdate();
      try {
        const savedPath = await invoke("save_project_dialog", { preferredFormat: "toml" });
        if (savedPath) {
          setFileStatus(savedPath);
          setStatus(`Проект сохранён в ${savedPath}`);
        }
      } catch (err) {
        setStatus(String(err), true);
      }
    });

    // PRO Mode: World Tree selection & CRUD
    el("world-tree").addEventListener("click", async (ev) => {
      const item = ev.target.closest(".tree-item");
      if (!item) return;

      await flushLanguageUpdate();

      if (item.dataset.languageId) {
        state.selectedLanguageId = item.dataset.languageId;
        state.selectedFamilyId = item.dataset.familyId;
        renderWorldTree();
        renderLab();
        await refreshAnalysis();
        await runGeneration();
      } else if (item.dataset.familyId) {
        state.selectedFamilyId = item.dataset.familyId;
        state.selectedLanguageId = null;
        renderWorldTree();
        renderLab();
      }
    });

    el("btn-add-family").addEventListener("click", async () => {
      const name = await openModal({
        title: "Новая языковая семья",
        description: "Введите название семьи языков или региона:",
        initialValue: "Новая семья",
      });
      if (!name || !name.trim()) return;
      state.project = await invoke("create_family", { name: name.trim() });
      const added = state.project.families[state.project.families.length - 1];
      state.selectedFamilyId = added.id;
      state.selectedLanguageId = null;
      renderWorldTree();
      renderLab();
    });

    el("btn-add-language").addEventListener("click", async () => {
      const famId = state.selectedFamilyId || state.project?.families[0]?.id;
      if (!famId) {
        setStatus("Сначала создайте языковую семью", true);
        return;
      }
      const name = await openModal({
        title: "Новый базовый язык",
        description: "Введите название праязыка:",
        initialValue: "Новый язык",
      });
      if (!name || !name.trim()) return;
      const res = await invoke("create_language", {
        familyId: famId,
        parentId: null,
        name: name.trim(),
      });
      state.project = res.project;
      state.selectedFamilyId = famId;
      state.selectedLanguageId = res.new_language_id;
      renderWorldTree();
      renderLab();
      await refreshAnalysis();
      await runGeneration();
    });

    el("btn-add-dialect").addEventListener("click", async () => {
      const parent = currentLanguage();
      if (!parent) {
        setStatus("Выберите базовый язык для создания диалекта", true);
        return;
      }
      const name = await openModal({
        title: `Новый диалект от «${parent.name}»`,
        description: "Наследует алфавит, морфемы и корпус родителя:",
        initialValue: `${parent.name} — диалект`,
      });
      if (!name || !name.trim()) return;
      const res = await invoke("create_language", {
        familyId: parent.family_id,
        parentId: parent.id,
        name: name.trim(),
      });
      state.project = res.project;
      state.selectedLanguageId = res.new_language_id;
      renderWorldTree();
      renderLab();
      await refreshAnalysis();
      await runGeneration();
    });

    el("btn-clone-node").addEventListener("click", async () => {
      if (state.selectedLanguageId) {
        const res = await invoke("clone_language", { languageId: state.selectedLanguageId });
        state.project = res.project;
        state.selectedLanguageId = res.new_language_id;
        renderWorldTree();
        renderLab();
        await refreshAnalysis();
      } else if (state.selectedFamilyId) {
        state.project = await invoke("clone_family", { familyId: state.selectedFamilyId });
        renderWorldTree();
      }
    });

    el("btn-delete-node").addEventListener("click", async () => {
      if (state.selectedLanguageId) {
        const lang = currentLanguage();
        const ok = await openModal({
          title: "Удалить язык / диалект?",
          description: `Узел «${lang?.name || ""}» и его дочерние диалекты будут удалены.`,
          inputVisible: false,
        });
        if (!ok) return;
        state.project = await invoke("delete_language", { languageId: state.selectedLanguageId });
        state.selectedLanguageId = state.project.languages[0]?.id || null;
        renderWorldTree();
        renderLab();
        await refreshAnalysis();
      } else if (state.selectedFamilyId) {
        const ok = await openModal({
          title: "Удалить языковую семью?",
          description: "Все языки внутри семьи будут удалены из дерева мира.",
          inputVisible: false,
        });
        if (!ok) return;
        state.project = await invoke("delete_family", { familyId: state.selectedFamilyId });
        state.selectedFamilyId = state.project.families[0]?.id || null;
        state.selectedLanguageId = state.project.languages[0]?.id || null;
        renderWorldTree();
        renderLab();
        await refreshAnalysis();
      }
    });

    el("lab-subtabs").addEventListener("click", (ev) => {
      const btn = ev.target.closest(".subtab");
      if (!btn) return;
      const target = btn.dataset.tab;
      document.querySelectorAll(".subtab").forEach((b) => b.classList.toggle("active", b === btn));
      document.querySelectorAll(".tab-pane").forEach((p) => {
        p.classList.toggle("active", p.id === `tab-${target}`);
      });
    });

    [
      "lang-name-input",
      "lang-desc-input",
      "lang-inherit-corpus",
      "corpus-textarea",
      "gen-count",
      "gen-min-len",
      "gen-max-len",
      "gen-order",
      "gen-temp",
      "gen-seed",
      "gen-max-cc",
      "gen-max-vv",
      "gen-allow-corpus-clusters",
      "gen-forbid-corpus-dup",
      "alpha-vowels",
      "alpha-consonants",
      "alpha-sonorants",
      "alpha-voiced",
      "alpha-voiceless",
      "alpha-modifiers",
      "morph-avoid-double",
      "morph-smooth-hiatus",
    ].forEach((id) => {
      el(id).addEventListener("input", () => scheduleSaveLanguage());
      el(id).addEventListener("change", () => scheduleSaveLanguage(40));
    });

    el("btn-add-rule").addEventListener("click", async () => {
      const lang = currentLanguage();
      if (!lang) return;
      const notation = el("rule-notation-input").value.trim();
      const name = el("rule-name-input").value.trim();
      if (!notation) return;
      try {
        const rule = await invoke("parse_sound_rule", { notation, name });
        lang.sound_changes.rules.push(rule);
        el("rule-notation-input").value = "";
        el("rule-name-input").value = "";
        renderRulesList(lang);
        await flushLanguageUpdate();
      } catch (err) {
        setStatus(String(err), true);
      }
    });

    el("rule-presets").addEventListener("click", async (ev) => {
      const chip = ev.target.closest(".chip");
      const lang = currentLanguage();
      if (!chip || !lang) return;
      try {
        const rule = await invoke("parse_sound_rule", {
          notation: chip.dataset.rule,
          name: chip.dataset.label || "",
        });
        lang.sound_changes.rules.push(rule);
        renderRulesList(lang);
        await flushLanguageUpdate();
      } catch (err) {
        setStatus(String(err), true);
      }
    });

    el("rules-list").addEventListener("click", async (ev) => {
      const lang = currentLanguage();
      if (!lang) return;
      const rules = lang.sound_changes.rules;
      const idx = parseInt(ev.target.dataset.idx, 10);
      if (Number.isNaN(idx)) return;

      if (ev.target.classList.contains("rule-toggle")) {
        rules[idx].enabled = ev.target.checked;
        await flushLanguageUpdate();
      } else if (ev.target.classList.contains("rule-up") && idx > 0) {
        [rules[idx - 1], rules[idx]] = [rules[idx], rules[idx - 1]];
        renderRulesList(lang);
        await flushLanguageUpdate();
      } else if (ev.target.classList.contains("rule-down") && idx + 1 < rules.length) {
        [rules[idx + 1], rules[idx]] = [rules[idx], rules[idx + 1]];
        renderRulesList(lang);
        await flushLanguageUpdate();
      } else if (ev.target.classList.contains("rule-del")) {
        rules.splice(idx, 1);
        renderRulesList(lang);
        await flushLanguageUpdate();
      }
    });

    el("morphology-cards").addEventListener("input", (ev) => {
      const lang = currentLanguage();
      if (!lang) return;
      const catId = ev.target.dataset.cat;
      if (!catId) return;
      const cfg = lang.morphology.categories.find((c) => c.category === catId);
      if (!cfg) return;

      const card = ev.target.closest(".morph-card");
      if (ev.target.classList.contains("morph-prefixes")) {
        cfg.prefixes = ev.target.value
          .split(",")
          .map((s) => s.replace(/^\s+/, ""))
          .filter((s) => s.trim().length > 0);
      } else if (ev.target.classList.contains("morph-suffixes")) {
        cfg.suffixes = ev.target.value
          .split(",")
          .map((s) => s.trim())
          .filter((s) => s.length > 0);
      } else if (ev.target.classList.contains("morph-pref-prob")) {
        cfg.prefix_probability = parseFloat(ev.target.value);
        card.querySelector(".pref-val").textContent = `${Math.round(cfg.prefix_probability * 100)}%`;
      } else if (ev.target.classList.contains("morph-suf-prob")) {
        cfg.suffix_probability = parseFloat(ev.target.value);
        card.querySelector(".suf-val").textContent = `${Math.round(cfg.suffix_probability * 100)}%`;
      } else if (ev.target.classList.contains("morph-conn")) {
        const v = ev.target.value.trim();
        cfg.connecting_vowel = v.length > 0 ? v : null;
      }

      scheduleSaveLanguage();
    });

    el("category-tabs").addEventListener("click", async (ev) => {
      const btn = ev.target.closest(".cat-btn");
      if (!btn) return;
      state.activeCategory = btn.dataset.cat;
      document
        .querySelectorAll(".cat-btn")
        .forEach((b) => b.classList.toggle("active", b.dataset.cat === state.activeCategory));
      await runGeneration();
    });

    el("btn-generate").addEventListener("click", () => runGeneration());

    el("results-list").addEventListener("click", async (ev) => {
      const idx = parseInt(ev.target.dataset.idx, 10);
      if (Number.isNaN(idx)) return;
      const item = state.generatedItems[idx];
      if (!item) return;

      if (ev.target.classList.contains("res-reroll")) {
        try {
          const exclude = state.generatedItems.map((i) => i.name);
          const replacement = await invoke("regenerate_single_name", {
            languageId: item.language_id,
            category: item.category,
            exclude,
          });
          state.generatedItems[idx] = replacement;
          renderResults();
        } catch (err) {
          setStatus(String(err), true);
        }
      } else if (ev.target.classList.contains("res-canon")) {
        state.project.canon = await invoke("add_to_canon", {
          item,
          notes: "",
          tags: [],
        });
        renderCanon();
        setStatus(`«${item.name}» добавлено в избранное`);
      }
    });

    // Favorites / Canon drawer actions
    el("canon-filter-cat").addEventListener("change", renderCanon);
    el("canon-search").addEventListener("input", renderCanon);

    el("canon-list").addEventListener("click", async (ev) => {
      if (!ev.target.classList.contains("canon-del")) return;
      const canonId = ev.target.dataset.id;
      state.project.canon = await invoke("remove_from_canon", { canonId });
      renderCanon();
      renderAllQuickColumns();
    });

    el("btn-clear-canon").addEventListener("click", async () => {
      if (!state.project?.canon.length) return;
      const ok = await openModal({
        title: "Очистить весь список избранного?",
        description: "Все сохранённые названия будут удалены.",
        inputVisible: false,
      });
      if (!ok) return;
      state.project.canon = await invoke("clear_canon");
      renderCanon();
      renderAllQuickColumns();
    });

    document.querySelectorAll(".export-btn").forEach((btn) => {
      btn.addEventListener("click", async () => {
        try {
          const path = await invoke("export_canon_dialog", {
            format: btn.dataset.format,
            itemsOverride: null,
          });
          if (path) setStatus(`Экспорт сохранён: ${path}`);
        } catch (err) {
          setStatus(String(err), true);
        }
      });
    });

    el("btn-copy-canon").addEventListener("click", async () => {
      try {
        const text = await invoke("export_canon_string", {
          format: "Txt",
          itemsOverride: null,
        });
        await navigator.clipboard.writeText(text);
        setStatus("Избранное скопировано в буфер обмена");
      } catch (err) {
        setStatus(String(err), true);
      }
    });
  }

  function escapeHtml(str) {
    return String(str ?? "")
      .replaceAll("&", "&amp;")
      .replaceAll("<", "&lt;")
      .replaceAll(">", "&gt;")
      .replaceAll('"', "&quot;")
      .replaceAll("'", "&#39;");
  }

  window.addEventListener("DOMContentLoaded", init);
})();
