(() => {
  const motion = matchMedia("(prefers-reduced-motion: reduce)");
  const theme = getComputedStyle(document.documentElement);
  const color = name => theme.getPropertyValue(name).trim();
  const ink = color("--ink");
  const { PI, sin, cos } = Math;
  const turn = PI * 2;

  function cube(ctx) {
    const clamp = value => Math.min(1, Math.max(0, value));
    const centerX = 50, centerY = 50;
    const axes = [[-35, -20], [35, -20], [0, 40]];
    const planes = axes.map(([ax, ay], face) => {
      const [bx, by] = axes[(face + 1) % axes.length];
      const det = ax * by - ay * bx;
      return { ax, ay, bx, by, ux: by / det, uy: -bx / det, vx: -ay / det, vy: ax / det };
    });
    const icons = ctx.canvas.closest(".hero") ? [...document.querySelectorAll(".workflow-copy .ph")] : [];
    const trail = icons.length === 3 ? document.createElement("canvas").getContext("2d") : null;
    const outlines = icons.map(icon => {
      const path = icon.querySelector("path");
      const length = path.getTotalLength();
      return Array.from({ length: 384 }, (_, i) => path.getPointAtLength(length * i / 384));
    });
    if (trail) {
      trail.canvas.hidden = true;
      trail.canvas.className = "face-flight";
      trail.canvas.setAttribute("aria-hidden", "true");
      document.body.append(trail.canvas);
    }
    function flight() {
      if (!trail) return;
      const box = ctx.canvas.getBoundingClientRect();
      const progress = motion.matches || innerWidth <= 860 ? 0 : clamp(-box.top / box.width);
      trail.canvas.hidden = !progress || progress === 1;
      if (trail.canvas.hidden) return;
      if (trail.canvas.width !== innerWidth || trail.canvas.height !== innerHeight) {
        trail.canvas.width = innerWidth;
        trail.canvas.height = innerHeight;
      }
      trail.clearRect(0, 0, innerWidth, innerHeight);
      return icons.map((icon, face) => {
        const target = icon.getBoundingClientRect();
        const t = clamp((progress - face * .055) / .88);
        const mix = t * t * (3 - 2 * t);
        const scale = box.width / 100;
        const [ax, ay] = axes[face], [bx, by] = axes[(face + 1) % 3];
        return {
          mix, scale, unit: target.width / 256,
          x: box.left + (centerX + (ax + bx) / 2) * scale,
          y: box.top + (centerY + (ay + by) / 2) * scale,
          tx: target.left + target.width / 2, ty: target.top + target.height / 2,
        };
      });
    }
    function bounded(value, shift, low, high) {
      const room = Math.max(0, shift < 0 ? value - low : high - value);
      const distance = Math.abs(shift);
      if (distance <= room * .6) return value + shift;
      const cushion = room * .4;
      return value + Math.sign(shift) * (room - cushion * cushion / (distance - room * .2));
    }
    const gradients = [
      [10, 50, ink, color("--cube-top")],
      [30, 90, color("--cube-right"), color("--cube-violet")],
      [30, 90, color("--cube-left"), color("--cube-sky")],
    ];
    const raster = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
    let image, palette;
    function resize(width) {
      image = ctx.createImageData(width, width);
      raster.canvas.width = 3;
      raster.canvas.height = width;
      gradients.forEach(([top, bottom, from, to], index) => {
        const gradient = raster.createLinearGradient(0, top * width / 100, 0, bottom * width / 100);
        gradient.addColorStop(0, from);
        gradient.addColorStop(1, to);
        raster.fillStyle = gradient;
        raster.fillRect(index, 0, 1, width);
      });
      palette = raster.getImageData(0, 0, 3, width).data;
    }

    function plot(index, shade, alpha) {
      const pixels = image.data;
      if (alpha <= pixels[index + 3]) return;
      pixels[index] = palette[shade];
      pixels[index + 1] = palette[shade + 1];
      pixels[index + 2] = palette[shade + 2];
      pixels[index + 3] = alpha;
    }

    let pointer, previous, grip, lastTime;
    function position(event, lockedFace) {
      const scale = 100 / ctx.canvas.clientWidth;
      const x = event.offsetX * scale - centerX, y = event.offsetY * scale - centerY;
      for (const [face, plane] of planes.entries()) {
        if (lockedFace !== undefined && face !== lockedFace) continue;
        const u = plane.ux * x + plane.uy * y;
        const v = plane.vx * x + plane.vy * y;
        if (lockedFace === undefined && (u < 0 || v < 0 || u > 1 || v > 1)) continue;
        const a = Math.max(0, Math.min(1, u)), b = Math.max(0, Math.min(1, v));
        return { face, x: centerX + plane.ax * a + plane.bx * b, y: centerY + plane.ay * a + plane.by * b };
      }
    }
    function release() {
      pointer = previous = grip = undefined;
    }
    ctx.canvas.addEventListener("pointerdown", event => {
      if (motion.matches || !event.isPrimary || event.button !== 0) return;
      const origin = position(event);
      if (!origin) return;
      grip = { origin, point: origin, id: event.pointerId };
      previous = pointer = undefined;
      ctx.canvas.setPointerCapture(event.pointerId);
      const start = origin.face * perFace;
      for (let i = start; i < start + perFace; i++) {
        const p = particles[i];
        const dx = p.x - origin.x, dy = p.y - origin.y;
        p.weight = Math.exp(-(dx * dx + dy * dy) / 115);
        p.grabX = p.x;
        p.grabY = p.y;
      }
    });
    ctx.canvas.addEventListener("pointermove", event => {
      if (motion.matches || !event.isPrimary) return;
      const point = position(event, grip?.origin.face);
      if (!point) return release();
      if (grip) {
        if (event.pointerId !== grip.id) return;
        grip.point = point;
      } else {
        if (previous?.face !== point.face) previous = point;
        pointer = point;
      }
    });
    ctx.canvas.addEventListener("pointerleave", () => {
      if (!grip) release();
    });
    ctx.canvas.addEventListener("lostpointercapture", release);
    ctx.canvas.addEventListener("pointercancel", release);
    window.addEventListener("blur", release);
    document.addEventListener("visibilitychange", release);
    motion.addEventListener("change", release);
    let entered;
    const rows = ctx.canvas.closest(".hero") ? 48 : 24;
    const columns = 60;
    const perFace = rows * columns;
    const particles = Array.from({ length: perFace * 3 }, (_, i) => {
      const row = (Math.floor(i / columns) % rows + .5) / rows;
      return {
        x: 0, y: 0, vx: 0, vy: 0, offsetX: 0, offsetY: 0,
        grabX: 0, grabY: 0, weight: 0,
        row, amplitude: sin(row * PI),
        start: (i % columns + Math.random() * .55) / columns,
        phase: Math.random() * turn,
        speed: .055 + .018 * sin(Math.floor(i / columns) * .28),
        size: .17 + Math.random() * .25,
      };
    });
    return time => {
      const width = ctx.canvas.width;
      if (image?.width !== width) resize(width);
      image.data.fill(0);
      const scale = width / 100;
      const elapsed = time - (lastTime ?? time);
      lastTime = time;
      const dt = Math.min(.05, Math.max(0, elapsed));
      const settle = motion.matches || elapsed > .5;
      entered ??= time;
      const intro = motion.matches ? 1 : clamp((time - entered) / .94);
      const paths = flight();
      const margin = Math.max(.012, 4 / width);
      const span = .967 - margin;
      const dx = previous && !grip ? pointer.x - previous.x : 0;
      const dy = previous && !grip ? pointer.y - previous.y : 0;
      const lengthSq = dx * dx + dy * dy;
      const speed = Math.sqrt(lengthSq) / Math.max(dt, .001);
      const push = lengthSq ? Math.min(7 + 7 * speed / (speed + 65), 115 / Math.sqrt(lengthSq)) : 0;
      const stride = width * 4;
      for (let face = 0; face < 3; face++) {
        const { ax, ay, bx, by, ux, uy, vx, vy } = planes[face];
        const path = paths?.[face];
        if (path) {
          trail.fillStyle = face ? gradients[face][2] : gradients[face][3];
          trail.globalAlpha = .72 * (1 - clamp((path.mix - .72) / .28));
        }
        const dragging = grip?.origin.face === face;
        const hovering = !grip && pointer?.face === face;
        const damping = dragging ? 36 : 9;
        const frequency = dragging ? 23 : 12;
        const decay = Math.exp(-damping * dt);
        const positionGain = decay * cos(frequency * dt);
        const velocityGain = decay * sin(frequency * dt) / frequency;
        const stiffness = damping * damping + frequency * frequency;
        const start = face * perFace;
        for (let i = start; i < start + perFace; i++) {
          const p = particles[i];
          const held = dragging && p.weight > .001;
          if (!motion.matches) {
            p.start = (p.start + dt * p.speed * (held ? 0 : 1)) % 1;
          }
          const t = p.start;
          const wave = sin(t * turn + p.row * 5 + time * (.45 + .12 * face) + face * 2);
          const u = .033 + t * span;
          const v = .033 + p.row * span + p.amplitude *
            (.045 * wave + .009 * sin(p.phase + time * 1.5));
          const x = centerX + ax * u + bx * v;
          const y = centerY + ay * u + by * v;
          let targetX = 0, targetY = 0;
          if (settle) {
            p.offsetX = p.offsetY = p.vx = p.vy = 0;
          } else if (held) {
            targetX = (p.grabX + grip.point.x - grip.origin.x - x) * p.weight;
            targetY = (p.grabY + grip.point.y - grip.origin.y - y) * p.weight;
          } else if (hovering) {
            const rx = x - pointer.x, ry = y - pointer.y;
            const radiusSq = rx * rx + ry * ry;
            if (radiusSq < 400) {
              const attraction = .36 * Math.exp(-radiusSq / 85);
              targetX = -rx * attraction;
              targetY = -ry * attraction;
            }
            if (lengthSq) {
              const sx = p.x - previous.x, sy = p.y - previous.y;
              const along = Math.max(0, Math.min(1, (sx * dx + sy * dy) / lengthSq));
              const distanceSq = (sx - along * dx) ** 2 + (sy - along * dy) ** 2;
              if (distanceSq < 400) {
                const impulse = push * Math.exp(-distanceSq / 65);
                p.vx += dx * impulse;
                p.vy += dy * impulse;
              }
            }
          }
          const deltaX = p.offsetX - targetX, deltaY = p.offsetY - targetY;
          p.offsetX = targetX + positionGain * deltaX + velocityGain * (p.vx + damping * deltaX);
          p.offsetY = targetY + positionGain * deltaY + velocityGain * (p.vy + damping * deltaY);
          p.vx = positionGain * p.vx - velocityGain * (damping * p.vx + stiffness * deltaX);
          p.vy = positionGain * p.vy - velocityGain * (damping * p.vy + stiffness * deltaY);
          const a = bounded(u, ux * p.offsetX + uy * p.offsetY, .025, 1 - margin);
          const b = bounded(v, vx * p.offsetX + vy * p.offsetY, .025, 1 - margin);
          p.x = centerX + ax * a + bx * b;
          p.y = centerY + ay * a + by * b;
          const scatter = intro === 1 ? 0 : (1 - clamp((intro - p.phase * .04) / .74)) ** 3;
          const x0 = p.x + scatter * (50 + 48 * cos(p.phase) - p.x);
          const y0 = p.y + scatter * (50 + 48 * sin(p.phase) - p.y);
          if (path?.mix > 0) {
            const m = path.mix;
            if (p.phase / turn < .8 * m * m) continue;
            const outline = outlines[face][i % outlines[face].length];
            const shrink = (1 - m) ** 2;
            const trace = path.unit * m;
            const sx = path.x + (path.tx - path.x) * m + (outline.x - 128) * trace;
            const sy = path.y + (path.ty - path.y) * m + (outline.y - 128) * trace;
            const size = p.size * Math.min(6, path.scale) * (1 - .65 * m);
            trail.fillRect(sx + (x0 - centerX - (ax + bx) / 2) * path.scale * shrink,
              sy + (y0 - centerY - (ay + by) / 2) * path.scale * shrink, size, size);
            continue;
          }
          const px = x0 * scale, py = y0 * scale;
          if (px < 0 || py < 0 || px >= width - 1 || py >= width - 1) continue;
          const ix = Math.floor(px), iy = Math.floor(py);
          const fx = px - ix, fy = py - iy;
          const index = iy * stride + ix * 4;
          const shade = (iy * 3 + face) * 4;
          const alpha = (.48 + .22 * wave + .2 * cos(p.phase + time) + (face === 0 ? .1 : 0)) *
            p.size * Math.min(3000, scale * 500);
          plot(index, shade, alpha * (1 - fx) * (1 - fy));
          plot(index + 4, shade, alpha * fx * (1 - fy));
          plot(index + stride, shade, alpha * (1 - fx) * fy);
          plot(index + stride + 4, shade, alpha * fx * fy);
        }
      }
      if (!grip) previous = pointer;
      ctx.putImageData(image, 0, 0);
    };
  }

  function mount(canvas) {
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    const draw = cube(ctx);
    let visible = false, pending = 0;
    function schedule() {
      if (visible && !document.hidden && !pending) pending = requestAnimationFrame(tick);
    }
    function tick(now) {
      pending = 0;
      if (!visible || document.hidden || !canvas.width) return;
      draw(motion.matches ? 0 : now / 1000);
      if (!motion.matches) schedule();
    }
    new ResizeObserver(() => {
      const width = Math.min(520, Math.round(canvas.clientWidth * devicePixelRatio));
      if (!width) return;
      canvas.width = canvas.height = width;
      ctx.setTransform(width / 100, 0, 0, width / 100, 0, 0);
      ctx.lineCap = ctx.lineJoin = "round";
      schedule();
    }).observe(canvas);
    new IntersectionObserver(([entry]) => {
      visible = entry.isIntersecting;
      if (!visible && canvas.closest(".hero")) {
        const overlay = document.querySelector(".face-flight");
        if (overlay) overlay.hidden = true;
      }
      schedule();
    }).observe(canvas);
    document.addEventListener("visibilitychange", schedule);
    motion.addEventListener("change", schedule);
  }
  document.querySelectorAll(".particle-cube").forEach(mount);
})();
