(function () {
  'use strict';
  var cfg = window.__EPUB_CONFIG__ || {};
  var wrap = null;
  var clip = null;
  var page = 0;
  var pages = 1;
  var rtlFlow = false;
  var vertical = false;
  var lastTouchX = null;
  var lastTouchY = null;
  var swipedAt = 0;
  var laidOut = false;
  var zoom = 1, panX = 0, panY = 0;
  var spreadMode = 0; // 0:自動(横長) 1:常に見開き 2:常に1ページ（アプリ側から通知）
  var pagesPerView = 1;
  var currentContentWidth = 0;
  var basePadX = 18;
  var pinchDist0 = 0, pinchZoom0 = 1, panLast = null, zoomMovedAt = 0, lastTapAt = 0;
  var zoomCenterX = 0, zoomCenterY = 0;
  function applyZoom() {
    var b = bridge();
    if (b && b.zoom) {
      // 見開きでも両ページ一緒に拡大するため、画面全体の変形はアプリ側に任せる
      try { b.zoom(zoom, panX, panY, zoomCenterX, zoomCenterY); } catch (e) {}
      return;
    }
    if (!clip) return;
    clip.style.transformOrigin = '50% 50%';
    clip.style.transform = zoom === 1 && panX === 0 && panY === 0 ? ''
      : 'translate(' + panX + 'px,' + panY + 'px) scale(' + zoom + ')';
  }
  function resetZoom() { zoom = 1; panX = 0; panY = 0; applyZoom(); }
  var pageOffsets = [0];

  function bridge() {
    return window.EpubBridge || null;
  }
  function report() {
    var b = bridge();
    if (!b) return;
    var frac = pages <= 1 ? 0 : page / (pages - 1);
    var chapterProgress = pages <= 1 ? 1 : Math.min(page + pagesPerView, pages) / pages;
    try { b.pageInfo(cfg.gen || 0, cfg.idx || 0, page, pages, Math.round(frac * 1000), Math.round(chapterProgress * 1000)); } catch (e) {}
  }
  function applyTransform() {
    if (!wrap) return;
    if (cfg.mode === 'fixed') return;
    var offset = pageOffsets[Math.min(page, pageOffsets.length - 1)] || 0;
    if (clip) {
      var extra = 0;
      if (pagesPerView === 2 && page + 2 < pageOffsets.length) {
        // 見開き2ページ分の実幅に表示範囲を合わせ、端の行が半分見えるのを防ぐ
        var span = pageOffsets[page + 2] - offset;
        if (span > currentContentWidth) offset += span - currentContentWidth;
        else extra = currentContentWidth - span;
      }
      clip.style.left = (basePadX + extra / 2) + 'px';
      clip.style.right = (basePadX + extra / 2) + 'px';
    }
    var x = rtlFlow ? offset : -offset;
    wrap.style.transform = 'translateX(' + x + 'px)';
  }
  function goTo(p) {
    p = Math.max(0, Math.min(pages - 1, p));
    if (p === page && laidOut) { report(); return true; }
    page = p;
    resetZoom();
    applyTransform();
    report();
    return true;
  }
  function step(delta) {
    // delta: +1 = 次へ, -1 = 前へ（見開きでは2ページ分進む）
    var target = page + delta * pagesPerView;
    if (target < 0 && page > 0) { goTo(0); return true; }
    if (target >= 0 && target < pages) { goTo(target); return true; }
    var b = bridge();
    if (b) {
      try { b.edge(delta > 0 ? 'next' : 'prev', cfg.idx || 0); } catch (e) {}
    }
    return false;
  }
  window.__epubStep = step;
  window.__epubGoToFraction = function (frac) {
    if (pages <= 1) return;
    goTo(Math.round(frac * (pages - 1)));
  };

  function contentExtent() {
    var left = Infinity, right = -Infinity;
    try {
      var range = document.createRange();
      range.selectNodeContents(wrap);
      var rects = range.getClientRects();
      for (var i = 0; i < rects.length; i++) {
        if (rects[i].width === 0 && rects[i].height === 0) continue;
        if (rects[i].left < left) left = rects[i].left;
        if (rects[i].right > right) right = rects[i].right;
      }
    } catch (e) {}
    if (!isFinite(left) || !isFinite(right) || right <= left) {
      var wr = wrap.getBoundingClientRect();
      return { left: wr.left, right: wr.right, width: Math.max(1, wr.width) };
    }
    return { left: left, right: right, width: right - left };
  }

  function computePageOffsets(extent, pageWidth) {
    // 行の切れ目に合わせてページ送り量を決める（行が欠けたり飛んだりしないように）
    var lines = [];
    try {
      var range = document.createRange();
      range.selectNodeContents(wrap);
      var rects = range.getClientRects();
      for (var i = 0; i < rects.length; i++) {
        var r = rects[i];
        if (r.width === 0 || r.height === 0) continue;
        var dist = rtlFlow ? (extent.right - r.right) : (r.left - extent.left);
        lines.push({ dist: dist, width: r.width });
      }
    } catch (e) {}
    if (!lines.length) return [0];
    lines.sort(function (a, b) { return a.dist - b.dist; });
    var offsets = [0];
    var windowEnd = pageWidth;
    var guard = 0;
    while (guard++ < 10000) {
      var next = null;
      for (var j = 0; j < lines.length; j++) {
        if (lines[j].dist + lines[j].width > windowEnd + 2 &&
            lines[j].dist > offsets[offsets.length - 1] + 2) {
          // 大きな挿絵が少しだけはみ出す場合は、次ページで繰り返さず先へ進む
          if (lines[j].width > pageWidth * 0.5 &&
              lines[j].dist + lines[j].width <= windowEnd + pageWidth * 0.2) {
            continue;
          }
          next = lines[j].dist;
          break;
        }
      }
      if (next == null) break;
      offsets.push(next);
      windowEnd = next + pageWidth;
    }
    return offsets;
  }

  function measureAndLayout(preserveFraction) {
    if (!wrap) return;
    var vw = window.innerWidth;
    var vh = window.innerHeight;
    if (cfg.mode === 'fixed') {
      var w = cfg.viewportW || vw;
      var h = cfg.viewportH || vh;
      var scale = Math.min(vw / w, vh / h);
      document.documentElement.style.background = '#111111';
      document.body.style.background = '#111111';
      wrap.style.position = 'absolute';
      wrap.style.width = w + 'px';
      wrap.style.height = h + 'px';
      // 見開きでは2ページが中央の綴じ目で合うよう、寄せる側を指定できる
      var align = cfg.align || 'center';
      var left = (vw - w * scale) / 2;
      if (align === 'left') left = 0;
      if (align === 'right') left = vw - w * scale;
      wrap.style.left = Math.max(0, left) + 'px';
      wrap.style.top = Math.max(0, (vh - h * scale) / 2) + 'px';
      wrap.style.transformOrigin = '0 0';
      wrap.style.transform = 'scale(' + scale + ')';
      wrap.style.overflow = 'hidden';
      pages = 1;
      page = 0;
      laidOut = true;
      report();
      return;
    }

    // 横長のウインドウでは小説（リフロー）も見開きにする
    var spread = spreadMode === 1 ? vw >= 760
      : spreadMode === 2 ? false
      : (vw >= 1000 && vw > vh * 1.15);
    pagesPerView = spread ? 2 : 1;
    // 横画面・広い画面では本文幅を抑えて中央寄せにする
    var contentWidth = Math.min(vw - 36, spread ? 1360 : 680);
    var pageWidth = spread ? (contentWidth - 36) / 2 : contentWidth;
    currentContentWidth = contentWidth;
    var padX = Math.max(18, Math.round((vw - contentWidth) / 2));
    basePadX = padX;
    if (clip) { clip.style.left = padX + 'px'; clip.style.right = padX + 'px'; }
    var padTop = 56;
    var padBottom = 44;
    wrap.style.position = 'absolute';
    wrap.style.top = padTop + 'px';
    wrap.style.height = Math.max(100, vh - padTop - padBottom) + 'px';
    wrap.style.fontSize = (cfg.fontScale || 100) + '%';
    if (vertical) {
      // 縦書きでは段（カラム）が左方向へ増える。段の高さ＝本文の高さにする
      wrap.style.columnWidth = Math.max(100, vh - padTop - padBottom) + 'px';
      wrap.style.columnGap = '36px';
      wrap.style.columnFill = 'auto';
      wrap.style.width = 'max-content';
      wrap.style.minWidth = contentWidth + 'px';
    } else {
      wrap.style.columnWidth = pageWidth + 'px';
      wrap.style.columnGap = '36px';
      wrap.style.columnFill = 'auto';
      wrap.style.width = contentWidth + 'px';
      wrap.style.minWidth = contentWidth + 'px';
    }
    if (rtlFlow) {
      wrap.style.right = '0';
      wrap.style.left = 'auto';
    } else {
      wrap.style.left = '0';
      wrap.style.right = 'auto';
    }
    // レイアウト確定後に、実際に文字・画像がある範囲を測る
    var extent = contentExtent();
    var contentW = extent.width;
    pageOffsets = computePageOffsets(extent, pageWidth);
    pages = pageOffsets.length;

    if (!laidOut) {
      if (cfg.anchor) {
        var el = document.getElementById(cfg.anchor) ||
                 document.querySelector('[name="' + cfg.anchor + '"]');
        if (el) {
          var er = el.getBoundingClientRect();
          var dist = rtlFlow ? (extent.right - er.right) : (er.left - extent.left);
          page = 0;
          for (var oi = 0; oi < pageOffsets.length; oi++) {
            if (pageOffsets[oi] <= dist + 2) page = oi;
          }
        } else {
          page = Math.round((cfg.frac || 0) * (pages - 1));
        }
      } else if ((cfg.frac || 0) >= 0.999) {
        page = pages - 1;
      } else {
        page = Math.round((cfg.frac || 0) * (pages - 1));
      }
    } else if (preserveFraction != null) {
      page = Math.round(preserveFraction * (pages - 1));
    }
    page = Math.max(0, Math.min(pages - 1, page));
    if (pagesPerView === 2) page -= page % 2;
    laidOut = true;
    applyTransform();
    report();
  }

  function init() {
    if (wrap) return;
    var body = document.body;
    if (!body) return;
    var cs = window.getComputedStyle(body);
    var hs = window.getComputedStyle(document.documentElement);
    var writingMode = cs.writingMode || hs.writingMode || '';
    vertical = writingMode.indexOf('vertical') === 0 || writingMode.indexOf('sideways') === 0;
    var direction = cs.direction || hs.direction || 'ltr';
    rtlFlow = writingMode === 'vertical-rl' || direction === 'rtl';
    if (cfg.mode !== 'fixed' && !vertical && cfg.progression === 'rtl' &&
        (document.documentElement.lang || '').indexOf('ja') === 0) {
      // 日本語EPUBで縦書き指定がCSS側のクラス等にある場合の保険はしない。
      // 実レイアウト（computed style）を正とする。
    }

    wrap = document.createElement('div');
    wrap.id = '__epub_wrap';
    if (writingMode) wrap.style.writingMode = writingMode;
    if (direction) wrap.style.direction = direction;
    var nodes = [];
    while (body.firstChild) nodes.push(body.removeChild(body.firstChild));
    for (var i = 0; i < nodes.length; i++) wrap.appendChild(nodes[i]);
    clip = document.createElement('div');
    clip.id = '__epub_clip';
    clip.style.position = 'fixed';
    clip.style.top = '0';
    clip.style.bottom = '0';
    clip.style.left = '0';
    clip.style.right = '0';
    clip.style.overflow = 'hidden';
    clip.appendChild(wrap);
    body.appendChild(clip);
    body.classList.add(cfg.mode === 'fixed' ? '__epub_fixed' : '__epub_reflow');

    measureAndLayout(null);
    // 画像・フォント読み込み後にページ数が変わることがあるので再測定する
    window.addEventListener('load', function () {
      var f = pages <= 1 ? 0 : page / (pages - 1);
      measureAndLayout(f);
    });
    setTimeout(function () {
      var f = pages <= 1 ? 0 : page / (pages - 1);
      measureAndLayout(f);
    }, 350);

    var resizeTimer = null;
    window.addEventListener('resize', function () {
      if (resizeTimer) clearTimeout(resizeTimer);
      resizeTimer = setTimeout(function () {
        var f = pages <= 1 ? 0 : page / (pages - 1);
        measureAndLayout(f);
      }, 150);
    });

    document.addEventListener('touchstart', function (e) {
      if (e.touches && e.touches.length === 2) {
        var dx = e.touches[0].clientX - e.touches[1].clientX;
        var dy = e.touches[0].clientY - e.touches[1].clientY;
        pinchDist0 = Math.sqrt(dx * dx + dy * dy);
        pinchZoom0 = zoom;
        zoomCenterX = (e.touches[0].clientX + e.touches[1].clientX) / 2;
        zoomCenterY = (e.touches[0].clientY + e.touches[1].clientY) / 2;
        lastTouchX = null;
        panLast = null;
      } else if (e.touches && e.touches.length === 1) {
        lastTouchX = e.touches[0].clientX;
        lastTouchY = e.touches[0].clientY;
        panLast = zoom > 1 ? { x: lastTouchX, y: lastTouchY } : null;
      } else {
        lastTouchX = null;
      }
    }, { passive: true });
    document.addEventListener('touchmove', function (e) {
      if (e.touches && e.touches.length === 2 && pinchDist0 > 0) {
        e.preventDefault();
        var dx = e.touches[0].clientX - e.touches[1].clientX;
        var dy = e.touches[0].clientY - e.touches[1].clientY;
        var dist = Math.sqrt(dx * dx + dy * dy);
        zoom = Math.max(1, Math.min(4, pinchZoom0 * dist / pinchDist0));
        zoomCenterX = (e.touches[0].clientX + e.touches[1].clientX) / 2;
        zoomCenterY = (e.touches[0].clientY + e.touches[1].clientY) / 2;
        if (zoom === 1) { panX = 0; panY = 0; }
        zoomMovedAt = Date.now();
        applyZoom();
      } else if (e.touches && e.touches.length === 1 && panLast && zoom > 1) {
        e.preventDefault();
        var spreadFactor = cfg.align && cfg.align !== 'center' ? 2 : 1;
        var mx = (zoom - 1) * window.innerWidth * spreadFactor / 2;
        var my = (zoom - 1) * window.innerHeight / 2;
        panX = Math.max(-mx, Math.min(mx, panX + e.touches[0].clientX - panLast.x));
        panY = Math.max(-my, Math.min(my, panY + e.touches[0].clientY - panLast.y));
        panLast = { x: e.touches[0].clientX, y: e.touches[0].clientY };
        zoomMovedAt = Date.now();
        applyZoom();
      }
    }, { passive: false });
    document.addEventListener('touchend', function (e) {
      if (!e.touches || e.touches.length === 0) {
        pinchDist0 = 0;
        panLast = null;
        if (zoom <= 1.01) resetZoom();
      }
      if (zoom > 1) { lastTouchX = null; return; }
      if (lastTouchX == null || !e.changedTouches || !e.changedTouches.length) return;
      var dx = e.changedTouches[0].clientX - lastTouchX;
      var dy = e.changedTouches[0].clientY - lastTouchY;
      lastTouchX = null;
      if (Math.abs(dx) > 60 && Math.abs(dx) > Math.abs(dy) * 1.5) {
        swipedAt = Date.now();
        var next = cfg.progression === 'rtl' ? dx > 0 : dx < 0;
        step(next ? 1 : -1);
      }
    }, { passive: true });

    document.addEventListener('click', function (e) {
      if (Date.now() - swipedAt < 350) return;
      if (Date.now() - zoomMovedAt < 350) return;
      if (zoom > 1) {
        var now = Date.now();
        if (now - lastTapAt < 350) { resetZoom(); lastTapAt = 0; return; }
        lastTapAt = now;
        var vw0 = window.innerWidth;
        if (e.clientX > vw0 * 0.35 && e.clientX < vw0 * 0.65) {
          var b0 = bridge();
          if (b0) { try { b0.tap(0); } catch (err) {} }
        }
        return;
      }
      var t = e.target;
      while (t && t !== document.body) {
        if (t.tagName && t.tagName.toLowerCase() === 'a' && t.getAttribute('href')) return;
        t = t.parentNode;
      }
      var vw = window.innerWidth;
      var x = e.clientX;
      var b = bridge();
      if (x > vw * 0.35 && x < vw * 0.65) {
        if (b) { try { b.tap(0); } catch (err) {} }
        return;
      }
      var leftSide = x <= vw * 0.35;
      var next = cfg.progression === 'rtl' ? leftSide : !leftSide;
      step(next ? 1 : -1);
    }, false);

    // ---- Mac版の追加: マウス・キーボード操作 ----
    // Command（またはControl）+ホイールで拡大、拡大中はドラッグで移動、ダブルクリックで戻る
    document.addEventListener('wheel', function (e) {
      if (!(e.metaKey || e.ctrlKey)) return;
      e.preventDefault();
      var factor = Math.exp(-e.deltaY * 0.002);
      zoom = Math.max(1, Math.min(4, zoom * factor));
      zoomCenterX = e.clientX;
      zoomCenterY = e.clientY;
      if (zoom <= 1.01) { zoom = 1; panX = 0; panY = 0; }
      zoomMovedAt = Date.now();
      applyZoom();
    }, { passive: false });

    var mousePanLast = null;
    var mouseDownAt = null;
    document.addEventListener('mousedown', function (e) {
      mouseDownAt = { x: e.clientX, y: e.clientY };
      mousePanLast = zoom > 1 ? { x: e.clientX, y: e.clientY } : null;
    }, false);
    document.addEventListener('mousemove', function (e) {
      if (!mousePanLast || zoom <= 1) return;
      var spreadFactor = cfg.align && cfg.align !== 'center' ? 2 : 1;
      var mx = (zoom - 1) * window.innerWidth * spreadFactor / 2;
      var my = (zoom - 1) * window.innerHeight / 2;
      panX = Math.max(-mx, Math.min(mx, panX + e.clientX - mousePanLast.x));
      panY = Math.max(-my, Math.min(my, panY + e.clientY - mousePanLast.y));
      mousePanLast = { x: e.clientX, y: e.clientY };
      zoomMovedAt = Date.now();
      applyZoom();
    }, false);
    document.addEventListener('mouseup', function () {
      mousePanLast = null;
      mouseDownAt = null;
    }, false);
    document.addEventListener('dblclick', function (e) {
      e.preventDefault();
      if (zoom > 1) resetZoom();
    }, false);

    window.addEventListener('message', function (e) {
      var d = e.data;
      if (!d || !d.__epubCommand || d.command !== 'setSpreadMode') return;
      if (spreadMode === d.mode) return;
      spreadMode = d.mode;
      var f = pages <= 1 ? 0 : page / (pages - 1);
      measureAndLayout(f);
    });

    document.addEventListener('keydown', function (e) {
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      var rtl = cfg.progression === 'rtl';
      var handled = true;
      switch (e.key) {
        case 'ArrowRight': step(rtl ? -1 : 1); break;
        case 'ArrowLeft': step(rtl ? 1 : -1); break;
        case 'ArrowDown':
        case 'PageDown': step(1); break;
        case 'ArrowUp':
        case 'PageUp': step(-1); break;
        case ' ':
          step(e.shiftKey ? -1 : 1);
          break;
        case 'Escape':
        case 'm':
        case 'M': {
          var b = bridge();
          if (b) { try { b.tap(0); } catch (err) {} }
          break;
        }
        default: handled = false;
      }
      if (handled) e.preventDefault();
    }, false);
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', init);
  } else {
    init();
  }
})();
