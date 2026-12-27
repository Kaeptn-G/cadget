// Plays a tour in a stage that looks like the app: the step being read
// decides the model, and each of its moves (press a key, click, type) is
// shown, or waits for the reader to do it. The data comes from cadget-docs
// (model.rs), lengths in mm, Z up.
(() => {
  "use strict";
  const tour = window.CADGET_TOUR;
  // Every text is here in both languages of the site.
  const german = document.documentElement.lang === "de";
  const inLanguage = (english, inGerman) => (german ? inGerman : english);
  const stage = document.querySelector(".stage");
  const $ = (selector) => stage.querySelector(selector);
  const canvas = $("canvas"), cursor = $(".cursor"), snap = $(".snap"), keycap = $(".keycap");
  const hint = $(".hint"), measure = $(".measure"), value = $(".measure output");
  const playButton = $(".play"), tryButton = $(".try");
  const sections = [...document.querySelectorAll(".step")];
  const dark = matchMedia("(prefers-color-scheme: dark)");
  const still = matchMedia("(prefers-reduced-motion: reduce)");

  let renderer;
  try {
    renderer = new THREE.WebGLRenderer({ canvas, antialias: true });
  } catch {
    hint.textContent = inLanguage(
      "This browser cannot show the 3D model (no WebGL).",
      "Dieser Browser kann das 3D-Modell nicht zeigen (kein WebGL).",
    );
    hint.hidden = false;
    return;
  }

  // ---------- drawing ----------

  // The same light as in the app: from above and to the right of the viewer.
  const light = { value: new THREE.Vector3() };
  const faceMaterial = (lit = 1) =>
    new THREE.ShaderMaterial({
      uniforms: { color: { value: new THREE.Color() }, light, lit: { value: lit } },
      vertexShader: `varying vec3 world;
        void main() {
          vec4 w = modelMatrix * vec4(position, 1.0);
          world = w.xyz;
          gl_Position = projectionMatrix * viewMatrix * w;
        }`,
      fragmentShader: `uniform vec3 color; uniform vec3 light; uniform float lit; varying vec3 world;
        void main() {
          vec3 n = normalize(cross(dFdx(world), dFdy(world)));
          float shade = 0.38 + 0.62 * abs(dot(n, light));
          gl_FragColor = vec4(color * mix(1.0, shade, lit), 1.0);
        }`,
      side: THREE.DoubleSide,
      polygonOffset: true,
      polygonOffsetFactor: 1,
      polygonOffsetUnits: 1,
    });
  const faces = { body: faceMaterial(), changed: faceMaterial(), section: faceMaterial(0), sketch: faceMaterial(0) };
  // Edges are thicker than the one pixel plain lines have.
  const lines = {
    edge: new THREE.LineMaterial({ linewidth: 1.6 }),
    guide: new THREE.LineMaterial({ linewidth: 1.4 }),
    grid: new THREE.LineBasicMaterial(),
    grid_major: new THREE.LineBasicMaterial(),
    axis_x: new THREE.LineBasicMaterial(),
    axis_y: new THREE.LineBasicMaterial(),
  };
  const thick = (points, material = lines.edge) => {
    const g = new THREE.LineSegmentsGeometry();
    g.setPositions(points);
    const l = new THREE.LineSegments2(g, material);
    l.frustumCulled = false;
    return l;
  };
  const thin = (points, material) => {
    const g = new THREE.BufferGeometry();
    g.setAttribute("position", new THREE.Float32BufferAttribute(points, 3));
    return new THREE.LineSegments(g, material);
  };

  const scene = new THREE.Scene();
  const pick = (indices, points) => {
    const out = new Float32Array(indices.length * 3);
    indices.forEach((p, i) => { for (let k = 0; k < 3; k++) out[i * 3 + k] = points[p * 3 + k]; });
    return out;
  };
  const shapes = tour.shapes.map((shape) => {
    const group = new THREE.Group();
    const points = new THREE.Float32BufferAttribute(shape.points, 3);
    for (const [name, material] of Object.entries(faces)) {
      if (!shape[name].length) continue;
      const g = new THREE.BufferGeometry();
      g.setAttribute("position", points);
      g.setIndex(shape[name]);
      const mesh = new THREE.Mesh(g, material);
      mesh.frustumCulled = false;
      group.add(mesh);
    }
    const edges = thick(pick(shape.edges, shape.points));
    if (shape.edges.length) group.add(edges);
    if (shape.guides.length) group.add(thick(pick(shape.guides, shape.points), lines.guide));
    group.visible = false;
    group.matrixAutoUpdate = false;
    scene.add(group);
    // Moves the corners, for push/pull in progress.
    const bend = (moved) => {
      points.array.set(moved);
      points.needsUpdate = true;
      edges.geometry.setPositions(pick(shape.edges, moved));
    };
    // What is selected has the colour of what is pointed out, as in the app.
    const select = (on) => {
      for (const m of group.children) {
        if (on && (m.material === faces.body || m.material === faces.sketch)) {
          m.userData.plain = m.material;
          m.material = faces.changed;
        } else if (!on && m.userData.plain) {
          m.material = m.userData.plain;
        }
      }
    };
    return { group, bend, select, points: shape.points };
  });

  // Ground grid, 10 mm apart. Its lines come in short pieces: some graphics
  // drivers drop long ones that reach behind the eye.
  const EXTENT = 300;
  const grids = { grid: [], grid_major: [], axis_x: [], axis_y: [] };
  for (let i = -EXTENT; i <= EXTENT; i += 10) {
    const plain = i % 100 ? "grid" : "grid_major";
    for (let k = -EXTENT; k < EXTENT; k += 10) {
      grids[i ? plain : "axis_x"].push(k, i, 0, k + 10, i, 0);
      grids[i ? plain : "axis_y"].push(i, k, 0, i, k + 10, 0);
    }
  }
  const grid = new THREE.Group();
  for (const name in grids) grid.add(thin(grids[name], lines[name]));
  // Just below the ground, so shapes drawn on it cover it.
  grid.position.z = -0.1;
  scene.add(grid);

  const FOV = 35;
  const camera = new THREE.PerspectiveCamera(FOV, 1, 1, 5000);
  camera.up.set(0, 0, 1);
  const controls = new THREE.OrbitControls(camera, canvas);
  controls.enablePan = false;
  // The page keeps the plain wheel, and on touch screens vertical swipes.
  canvas.addEventListener("wheel", (e) => { if (!e.ctrlKey) e.stopImmediatePropagation(); }, { capture: true });
  canvas.style.touchAction = "pan-y";

  // Direction from the model to the eye, as in the app.
  const flat = Math.SQRT1_2 * Math.cos(0.61548);
  const VIEWS = {
    iso: [flat, -flat, Math.sin(0.61548)],
    front: [0, -1, 0], back: [0, 1, 0], left: [-1, 0, 0], right: [1, 0, 0],
    top: [0, -1e-4, 1], bottom: [0, -1e-4, -1],
  };
  // Where the camera should be to see all of a step from `direction`.
  const framing = (step, direction) => {
    const lo = new THREE.Vector3(...step.min), hi = new THREE.Vector3(...step.max);
    const target = lo.clone().add(hi).multiplyScalar(0.5);
    const radius = Math.max(hi.distanceTo(lo) / 2, 1);
    const half = (FOV * Math.PI) / 360;
    const narrow = Math.min(half, Math.atan(Math.tan(half) * camera.aspect));
    const distance = (radius / Math.sin(narrow)) * 1.2;
    return { target, position: target.clone().addScaledVector(direction, distance) };
  };
  const direction = () => camera.position.clone().sub(controls.target).normalize();

  let current = -1;
  let queued = false;
  // Things in motion: functions of the time in ms, true once they are done.
  const motions = new Set();
  const redraw = () => {
    if (!queued) requestAnimationFrame(draw);
    queued = true;
  };
  const ease = (t) => t * t * (3 - 2 * t);
  // Calls `at` with 0 to 1; the promise is kept when it ends.
  const animate = (ms, at) =>
    new Promise((done) => {
      if (still.matches) { at(1); redraw(); done(); return; }
      let start;
      motions.add((now) => {
        start ??= now;
        const t = Math.min((now - start) / ms, 1);
        at(ease(t));
        if (t === 1) done();
        return t === 1;
      });
      redraw();
    });

  function draw(now) {
    queued = false;
    for (const m of [...motions]) if (m(now)) motions.delete(m);
    if (motions.size) redraw();
    controls.update();
    const view = direction();
    const right = new THREE.Vector3(0, 0, 1).cross(view).normalize();
    light.value.copy(view).multiplyScalar(0.6).addScaledVector(right, 0.45);
    light.value.z += 0.9;
    light.value.normalize();
    // Seen from below, the grid would hide the model.
    grid.visible = camera.position.z > 0;
    renderer.render(scene, camera);
    if (pointed) place(snap, project(pointed));
    if (cursorAt && !cursor.classList.contains("moving")) place(cursor, project(cursorAt));
  }
  controls.addEventListener("change", redraw);

  // ---------- cursor, snap marker, toolbar ----------

  let pointed = null; // the model point the snap marker shows
  let cursorAt = null; // the model point the cursor stays on
  const place = (el, [x, y]) => { el.style.transform = `translate(${x}px, ${y}px)`; };
  const project = (p) => {
    const v = new THREE.Vector3(...p).project(camera);
    return [((v.x + 1) / 2) * stage.clientWidth, ((1 - v.y) / 2) * stage.clientHeight];
  };
  const middle = (el) => {
    const a = el.getBoundingClientRect(), s = stage.getBoundingClientRect();
    return [a.left + a.width / 2 - s.left, a.top + a.height / 2 - s.top];
  };
  const toolButton = (name) => $(`[data-tool="${CSS.escape(name)}"]`);
  const keyFor = (name) => toolButton(name).querySelector("span").textContent;
  // The card below the toolbar belongs to the tool in hand.
  const card = () => $(".card:not([hidden])");
  const cardButton = (name) => card().querySelector(`[data-button="${CSS.escape(name)}"]`);
  const switchTo = (name) => {
    // These do something at once, the others stay on.
    if (["Flip", "Cut", "Close"].includes(name)) return name === "Flip" || hold("Select");
    for (const b of card().children) b.setAttribute("aria-pressed", b.dataset.button === name);
  };
  const hold = (name) => {
    for (const c of stage.querySelectorAll(".card")) c.hidden = c.dataset.for !== name;
    if (card()) switchTo(card().dataset.on);
    for (const b of stage.querySelectorAll("[data-tool]")) b.setAttribute("aria-pressed", b.dataset.tool === name);
    $(".measure span").textContent = toolButton(name).dataset.value;
  };
  const point = (p, label) => {
    pointed = p;
    snap.hidden = !p;
    snap.querySelector("span").textContent = label ?? "";
    redraw();
  };
  const show = (text) => {
    value.textContent = text || "—";
    measure.classList.toggle("typing", !!text);
  };
  // Every keyboard sends the same names here: "Ctrl+Z", "→", "O".
  const ARROWS = { ArrowRight: "→", ArrowLeft: "←", ArrowUp: "↑", ArrowDown: "↓", " ": "Space" };
  const keyOf = (e) => {
    const name = ARROWS[e.key] ?? (e.key.length === 1 ? e.key.toUpperCase() : e.key);
    return (e.ctrlKey || e.metaKey ? "Ctrl+" : "") + name;
  };

  // ---------- playing ----------

  // Whatever is under way stops once another run has begun.
  let run = 0;
  class Stopped extends Error {}
  const check = (id) => { if (id !== run) throw new Stopped(); };
  const wait = async (ms, id) => {
    await new Promise((r) => setTimeout(r, still.matches ? 0 : ms));
    check(id);
  };

  const showShapes = (list) => {
    shapes.forEach((s, i) => {
      s.group.visible = list.includes(i);
      s.group.matrix.identity();
      s.select(false);
    });
    redraw();
  };
  const select = (move) => {
    if (move.selects == null) return;
    if (!move.ctrl) shapes.forEach((s) => s.select(false));
    shapes[move.selects].select(true);
    redraw();
  };
  // What a move leaves in hand and selected.
  const settle = (move) => {
    if (move.tool) hold(move.tool);
    if (move.button) switchTo(move.button);
    if (move.key === "Ctrl+V") hold("Move");
    select(move);
  };

  // From the model before a move to the one after it.
  async function change(move, id) {
    const [kind, c] = Object.entries(move.change ?? {})[0] ?? [];
    const v = (a) => new THREE.Vector3(...a);
    if (kind === "draw") {
      const outline = thick(c.edges);
      scene.add(outline);
      const from = v(c.from);
      try {
        await animate(450, (t) => {
          const k = Math.max(t, 0.001);
          outline.scale.setScalar(k);
          outline.position.copy(from).multiplyScalar(1 - k);
        });
      } finally {
        scene.remove(outline);
        outline.geometry.dispose();
      }
      check(id);
      showShapes(move.shapes);
    } else if (kind === "stretch") {
      const s = shapes[c.shape];
      const at = (t) => {
        const moved = Float32Array.from(s.points);
        for (const p of c.points) for (let k = 0; k < 3; k++) moved[p * 3 + k] -= c.by[k] * (1 - t);
        s.bend(moved);
      };
      at(0);
      showShapes(move.shapes);
      await animate(800, at);
    } else if (kind === "place") {
      showShapes(move.shapes);
      const g = shapes[c.shape].group;
      const [from, to] = [v(c.from), v(c.to)];
      const before = new THREE.Quaternion(...c.turn), now = new THREE.Quaternion();
      const turns = Math.abs(before.w) < 0.99;
      const back = new THREE.Matrix4().makeTranslation(-to.x, -to.y, -to.z);
      await animate(turns ? 1100 : 900, (t) => {
        const at = from.clone().lerp(to, t);
        // In an arc, so it does not pass through the ground or the box.
        at.z += Math.sin(Math.PI * t) * (turns ? 30 : 12);
        g.matrix.compose(at, before.clone().slerp(now, t), new THREE.Vector3(1, 1, 1)).multiply(back);
      });
      g.matrix.identity();
    } else {
      showShapes(move.shapes);
    }
    check(id);
  }

  const items = () => (sections[current] ? [...sections[current].querySelectorAll("[data-move]")] : []);
  const mark = (index) =>
    items().forEach((b, i) => {
      b.parentElement.classList.toggle("done", i < index);
      if (i === index) b.setAttribute("aria-current", "step");
      else b.removeAttribute("aria-current");
    });

  async function glide(to, id) {
    if (cursor.hidden) {
      place(cursor, [stage.clientWidth * 0.6, stage.clientHeight * 0.8]);
      cursor.hidden = false;
      cursor.getBoundingClientRect();
    }
    cursorAt = null;
    cursor.classList.add("moving");
    place(cursor, to);
    await wait(480, id);
    cursor.classList.remove("moving");
  }
  async function press(el, id) {
    el.classList.add("down");
    await wait(130, id);
    el.classList.remove("down");
  }

  // Shows a key being pressed.
  async function strike(key, id, then) {
    keycap.textContent = key;
    keycap.hidden = false;
    await wait(300, id);
    await press(keycap, id);
    then();
    await wait(300, id);
    keycap.hidden = true;
  }

  // Shows a move being done.
  async function perform(move, id) {
    if (move.tool) {
      await strike(keyFor(move.tool), id, () => hold(move.tool));
    } else if (move.button) {
      await glide(middle(cardButton(move.button)), id);
      await press(cursor, id);
      switchTo(move.button);
      await wait(250, id);
    } else if (move.click) {
      await glide(project(move.click), id);
      cursorAt = move.click;
      point(move.click, move.snap);
      if (move.ctrl) keycap.textContent = "Ctrl";
      keycap.hidden = !move.ctrl;
      await wait(350, id);
      await press(cursor, id);
      keycap.hidden = true;
      settle(move);
    } else if (move.key) {
      await strike(move.key, id, () => {
        if (move.key === "O") point([0, 0, 0], move.snap);
        settle(move);
      });
    } else if (move.type) {
      for (let i = 1; i <= move.type.length; i++) {
        show(move.type.slice(0, i));
        await wait(170, id);
      }
      await wait(350, id);
    }
  }

  // Waits until the reader does the move.
  function expect(move, id) {
    const text = move.tool
      ? inLanguage(`${move.say}, or click it above.`, `${move.say} oder klicke es oben an.`)
      : move.button ? inLanguage(`${move.say} below the tools.`, `${move.say} unter den Werkzeugen.`)
      : move.click ? `${move.say}.`
      : move.key ? inLanguage(
        `${move.say}: press ${move.key} or click the key.`,
        `${move.say}: Drücke ${move.key} oder klicke auf die Taste.`,
      )
      : inLanguage(
        `${move.say} and press Enter, or click the box on the right.`,
        `${move.say} und drücke Enter, oder klicke auf das Feld rechts.`,
      );
    hint.textContent = text;
    hint.hidden = false;
    let want = null;
    if (move.tool) want = toolButton(move.tool);
    if (move.button) want = cardButton(move.button);
    if (move.type) want = measure;
    if (move.key || move.tool) {
      keycap.textContent = move.key ?? keyFor(move.tool);
      keycap.hidden = false;
      want ??= keycap;
    }
    if (move.click) {
      point(move.click, move.snap);
      want = snap;
    }
    want.classList.add("want");

    return new Promise((done, stop) => {
      const off = new AbortController();
      const on = (el, type, f) => el.addEventListener(type, f, { signal: off.signal, capture: true });
      const finish = (end) => {
        off.abort();
        want.classList.remove("want", "wrong");
        keycap.hidden = true;
        hint.hidden = true;
        end();
      };
      abandon = () => finish(() => stop(new Stopped()));
      const right = () => {
        want.blur?.();
        finish(done);
      };
      const wrong = (why) => {
        hint.textContent = why ?? text;
        hint.classList.remove("wrong");
        hint.getBoundingClientRect();
        hint.classList.add("wrong");
      };
      if (move.click) {
        let down = null;
        on(canvas, "pointerdown", (e) => { down = [e.clientX, e.clientY]; });
        on(canvas, "pointerup", (e) => {
          // A drag turns the model.
          if (!down || Math.hypot(e.clientX - down[0], e.clientY - down[1]) > 6) return;
          const s = stage.getBoundingClientRect(), [x, y] = project(move.click);
          if (Math.hypot(e.clientX - s.left - x, e.clientY - s.top - y) < 30) right();
          else wrong();
        });
      } else if (move.type) {
        on(measure, "click", () => { show(move.type); right(); });
      } else {
        on(want, "click", right);
      }
      if (move.tool) {
        on(keycap, "click", right);
        on($(".toolbar"), "click", (e) => {
          const b = e.target.closest("[data-tool]");
          if (b && b !== want) wrong(`${inLanguage("That is", "Das ist")} ${b.getAttribute("aria-label")}. ${text}`);
        });
      }
      let typed = "";
      const sizes = (s) => s.replaceAll(",", ".").split(";").map(Number).join();
      on(window, "keydown", (e) => {
        if (e.altKey || e.key === "Tab" || e.key === "Shift" || e.key === "Control") return;
        if (move.type) {
          if (/^[0-9.,;-]$/.test(e.key)) typed += e.key.replace(/[.,]/, inLanguage(".", ","));
          else if (e.key === "Backspace") typed = typed.slice(0, -1);
          else if (e.key !== "Enter" || !typed) return;
          else if (sizes(typed) === sizes(move.type)) right();
          else {
            wrong(`${inLanguage("The tour goes on with", "Die Tour geht weiter mit")} ${move.type}. ${text}`);
            typed = "";
          }
          e.preventDefault();
          show(typed || (off.signal.aborted ? move.type : ""));
          return;
        }
        const key = move.tool ? keyFor(move.tool) : move.key;
        if (key && keyOf(e) === key) {
          e.preventDefault();
          right();
        }
      });
    });
  }
  let abandon = null;

  let trying = false;
  async function play(from = 0) {
    abandon?.();
    abandon = null;
    const id = ++run;
    motions.forEach((m) => m !== flight && motions.delete(m));
    const step = tour.steps[current];
    const { moves } = step;
    // Unfinished pulls go back to how they end.
    shapes.forEach((s) => s.bend(s.points));
    showShapes(from ? moves[from - 1].shapes : step.start);
    hold("Select");
    for (const m of moves.slice(0, from)) {
      // A change leaves nothing selected here.
      if (m.change) shapes.forEach((s) => s.select(false));
      else settle(m);
      if (m.tool) hold(m.tool);
    }
    show("");
    point(null);
    hint.hidden = keycap.hidden = true;
    cursor.classList.remove("down", "moving");
    keycap.classList.remove("down");
    cursor.hidden = cursor.hidden || trying;
    if (playButton) playButton.textContent = inLanguage("Play again", "Nochmal");
    try {
      if (still.matches && !trying) {
        mark(-1);
        showShapes(moves.at(-1)?.shapes ?? step.start);
        return true;
      }
      mark(trying ? from : -1);
      await wait(from ? 100 : 700, id);
      for (let i = from; i < moves.length; i++) {
        const move = moves[i];
        mark(i);
        if (trying) {
          await expect(move, id);
          check(id);
          settle(move);
        } else {
          await perform(move, id);
        }
        // A typed value or a click that does something ends the operation.
        if (move.change || move.tool) point(null);
        if (move.change || move.shapes.join() !== (moves[i - 1]?.shapes ?? step.start).join()) await change(move, id);
        if (move.type) show("");
        await wait(trying ? 100 : 350, id);
      }
      mark(moves.length);
      point(null);
      cursor.hidden = true;
      cursorAt = null;
      if (trying) {
        const last = current === tour.steps.length - 1;
        hint.textContent = last
          ? inLanguage("Done. That was the last step.", "Fertig. Das war der letzte Schritt.")
          : inLanguage("Done. Scroll on to the next step.", "Fertig. Scrolle weiter zum nächsten Schritt.");
        hint.hidden = false;
      }
      return true;
    } catch (e) {
      if (e instanceof Stopped) return false;
      throw e;
    }
  }

  // ---------- which step ----------

  let flight = null;
  function go(index) {
    if (index === current) return;
    const step = tour.steps[index];
    const before = tour.steps[current];
    current = index;
    canvas.setAttribute("aria-label", `${inLanguage("3D model, step", "3D-Modell, Schritt")} ${index + 1}: ${step.title}`);
    // Whoever turned the model keeps the direction until a step asks for another.
    const from = before && before.view === step.view ? direction() : new THREE.Vector3(...VIEWS[step.view]).normalize();
    const to = framing(step, from);
    motions.delete(flight);
    if (before && !still.matches) {
      const [target, position] = [controls.target.clone(), camera.position.clone()];
      let start;
      flight = (now) => {
        start ??= now;
        const t = Math.min((now - start) / 600, 1);
        controls.target.lerpVectors(target, to.target, ease(t));
        camera.position.lerpVectors(position, to.position, ease(t));
        return t === 1;
      };
      motions.add(flight);
    } else {
      controls.target.copy(to.target);
      camera.position.copy(to.position);
    }
    sections.forEach((s, i) => {
      if (i === index) return;
      s.querySelectorAll("[data-move]").forEach((b) => {
        b.removeAttribute("aria-current");
        b.parentElement.classList.remove("done");
      });
    });
    return true;
  }
  controls.addEventListener("start", () => motions.delete(flight));

  function recolour() {
    const c = dark.matches ? tour.dark : tour.light;
    renderer.setClearColor(new THREE.Color(c.background));
    // Taken as they are, like in the app.
    for (const name in faces) faces[name].uniforms.color.value.setStyle(c[name], "srgb-linear");
    for (const name in lines) lines[name].color.set(c[name]);
    redraw();
  }

  function resize() {
    const { clientWidth: w, clientHeight: h } = stage;
    if (!w || !h) return;
    renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
    renderer.setSize(w, h, false);
    camera.aspect = w / h;
    // A little lower, so that the card below the tools does not cover the top of a model.
    camera.setViewOffset(w, h, 0, -h * 0.06, w, h);
    if (current >= 0) {
      const to = framing(tour.steps[current], direction());
      motions.delete(flight);
      controls.target.copy(to.target);
      camera.position.copy(to.position);
    }
    redraw();
  }

  recolour();
  resize();
  dark.addEventListener("change", recolour);
  new ResizeObserver(resize).observe(stage);

  if (stage.classList.contains("scrolled")) {
    // The step being read: the last one that starts above the reading line.
    // On narrow screens the stage covers the top of the page.
    const follow = () => {
      const box = stage.getBoundingClientRect();
      const narrow = box.width >= document.documentElement.clientWidth - 1;
      const top = narrow ? Math.min(box.bottom, innerHeight * 0.6) : 0;
      const reading = top + (innerHeight - top) * 0.5;
      let index = 0;
      sections.forEach((s, i) => { if (s.getBoundingClientRect().top < reading) index = i; });
      if (go(index)) play();
    };
    follow();
    addEventListener("scroll", follow, { passive: true });
    playButton.addEventListener("click", () => {
      trying = false;
      tryButton.setAttribute("aria-pressed", false);
      play();
    });
    tryButton.addEventListener("click", () => {
      trying = !trying;
      tryButton.setAttribute("aria-pressed", trying);
      tryButton.blur();
      play();
    });
    // A line of the instructions plays from there.
    sections.forEach((s, i) =>
      s.addEventListener("click", (e) => {
        const b = e.target.closest("[data-move]");
        if (!b) return;
        go(i);
        play(Number(b.dataset.move));
      }));
  } else {
    // By itself, over and over, while it is in view.
    const loop = async () => {
      // Starts where there is something to see.
      for (let i = 3; ; i = (i + 1) % tour.steps.length) {
        go(i);
        hint.hidden = true;
        if (!(await play())) return;
        await new Promise((r) => setTimeout(r, 1200));
        if (!visible) return;
      }
    };
    let visible = false;
    if (still.matches) {
      go(tour.steps.length - 2);
      play();
    } else {
      const seen = new IntersectionObserver(([e]) => {
        const was = visible;
        visible = e.isIntersecting;
        if (visible && !was) loop();
      });
      seen.observe(stage);
    }
  }
})();
