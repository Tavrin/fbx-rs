// Orthographic preview with painter's ordering. Kept separate from import so
// the worker can be used by a WebGL/WebGPU renderer without this dependency.
export function preview(canvas, wire, reset) {
  const ctx = canvas.getContext("2d");
  let faces = [], yaw, pitch, drag, frame;
  function refresh() {
    if (!frame) frame = requestAnimationFrame(draw);
  }
  function home() {
    yaw = 0.53;
    pitch = 0.48;
    refresh();
  }
  function rotate(dx, dy) {
    yaw += dx;
    pitch = Math.max(-1.5, Math.min(1.5, pitch + dy));
    refresh();
  }
  reset.onclick = home;
  wire.onclick = () => {
    wire.ariaPressed = wire.ariaPressed === "true" ? "false" : "true";
    refresh();
  };
  canvas.onpointerdown = e => {
    canvas.setPointerCapture(e.pointerId);
    drag = e;
  };
  canvas.onlostpointercapture = () => { drag = null; };
  canvas.onpointermove = e => {
    if (drag?.pointerId !== e.pointerId) return;
    rotate((drag.clientX-e.clientX)/110, (e.clientY-drag.clientY)/110);
    drag = e;
  };
  canvas.onkeydown = e => {
    const delta = {ArrowLeft:[0.1,0],ArrowRight:[-0.1,0],ArrowUp:[0,0.1],ArrowDown:[0,-0.1]}[e.key];
    if (delta) { e.preventDefault(); rotate(...delta); }
  };
  new ResizeObserver(refresh).observe(canvas);

  function draw() {
    frame = null;
    const w = canvas.clientWidth, h = canvas.clientHeight, ratio = Math.min(2, devicePixelRatio);
    canvas.width = w*ratio;
    canvas.height = h*ratio;
    ctx.setTransform(ratio,0,0,ratio,w*ratio/2,h*ratio/2);
    ctx.fillStyle = "#b5d7ee26";
    for (let x=0; x<w; x+=26) {
      for (let y=0; y<h; y+=26) ctx.fillRect(x-w/2,y-h/2,1.3,1.3);
    }
    if (!faces.length) return;
    const c = Math.cos(yaw), s = Math.sin(yaw), u = Math.cos(pitch), v = Math.sin(pitch);
    let extent = 0;
    for (const f of faces) {
      f.z = 0;
      for (let i=0; i<9; i+=3) {
        const x = f.p[i], y = f.p[i+1], z = f.p[i+2];
        const d = s*x + c*z;
        const px = c*x - s*z, py = v*d - u*y;
        f.xy[i] = px;
        f.xy[i+1] = py;
        f.z += d*u + v*y;
        extent = Math.max(extent, Math.abs(px)/(w*.43), Math.abs(py)/(h*.38));
      }
    }
    if (!extent || !Number.isFinite(extent)) return;
    const lines = wire.ariaPressed === "true";
    ctx.lineJoin = "round";
    ctx.lineWidth = lines ? 0.85 : 0.55;
    faces.sort((a,b) => a.z-b.z);
    for (const {xy, color} of faces) {
      ctx.beginPath();
      ctx.moveTo(xy[0]/extent,xy[1]/extent);
      ctx.lineTo(xy[3]/extent,xy[4]/extent);
      ctx.lineTo(xy[6]/extent,xy[7]/extent);
      ctx.closePath();
      ctx.fillStyle = color;
      ctx.strokeStyle = lines ? "#122633c9" : color;
      ctx.fill();
      ctx.stroke();
    }
  }
  return points => {
    const lo = [Infinity,Infinity,Infinity], hi = lo.map(x => -x);
    points.forEach((v,i) => {
      lo[i%3] = Math.min(lo[i%3],v);
      hi[i%3] = Math.max(hi[i%3],v);
    });
    const center = lo.map((v,i) => (v+hi[i])/2);
    faces = [];
    for (let i=0; i<points.length; i+=9) {
      const p = Array.from(points.subarray(i,i+9), (x,j) => x-center[j%3]);
      const a = p[3]-p[0], b = p[4]-p[1], c = p[5]-p[2];
      const d = p[6]-p[0], e = p[7]-p[1], f = p[8]-p[2];
      const x = b*f-c*e, y = c*d-a*f, z = a*e-b*d;
      const light = (-x*.75 + y*.6 + z*.25) / (Math.hypot(x,y,z) || 1);
      const t = .5 + (p[1]+p[4]+p[7]) / (3*(hi[1]-lo[1] || 1));
      const rgb = t>.76 ? [242,244,235] : t>.58 ? [248,156,87] : t>.44 ? [211,100,54]
        : t>.3 ? [72,143,143] : t>.16 ? [54,123,136] : t>.12 ? [54,159,183] : [61,92,112];
      const color = `rgb(${rgb.map(n => Math.round(n*(.72+.35*light))).join(",")})`;
      faces.push({p, color, xy: new Float64Array(9)});
    }
    home();
  };
}
