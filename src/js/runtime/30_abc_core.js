function turboReadU30(buf, p) {
    let r = 0;
    let s = 0;
    for (let i = 0; i < 5; i++) {
        if (p >= buf.length) return null;
        const b = buf[p++];
        r |= (b & 0x7f) << s;
        if (!(b & 0x80)) return [r >>> 0, p];
        s += 7;
    }
    return null;
}

function turboWriteU30(v) {
    const out = [];
    v >>>= 0;
    do {
        let b = v & 0x7f;
        v >>>= 7;
        if (v) b |= 0x80;
        out.push(b);
    } while (v);
    return Buffer.from(out);
}

function turboSkipAbcTraits(buf, p) {
    const cr = turboReadU30(buf, p);
    if (!cr) return -1;
    const cnt = cr[0];
    p = cr[1];
    for (let i = 0; i < cnt; i++) {
        const nr = turboReadU30(buf, p);
        if (!nr || nr[1] >= buf.length) return -1;
        p = nr[1];
        const k = buf[p++];
        const tk = k & 0x0f;
        if (tk === 0 || tk === 6) {
            let r = turboReadU30(buf, p); if (!r) return -1; p = r[1];
            r = turboReadU30(buf, p); if (!r) return -1; p = r[1];
            r = turboReadU30(buf, p); if (!r) return -1; p = r[1];
            if (r[0]) {
                if (p >= buf.length) return -1;
                p++;
            }
        } else if (tk >= 1 && tk <= 5) {
            let r = turboReadU30(buf, p); if (!r) return -1; p = r[1];
            r = turboReadU30(buf, p); if (!r) return -1; p = r[1];
        } else {
            return -1;
        }
        if (k & 0x40) {
            const mr = turboReadU30(buf, p);
            if (!mr) return -1;
            const mc = mr[0];
            p = mr[1];
            for (let j = 0; j < mc; j++) {
                const xr = turboReadU30(buf, p);
                if (!xr) return -1;
                p = xr[1];
            }
        }
    }
    return p;
}

function turboParseAbcTraits(buf, p) {
    const cr = turboReadU30(buf, p);
    if (!cr) return null;
    const cnt = cr[0];
    p = cr[1];
    const traits = [];
    for (let i = 0; i < cnt; i++) {
        const nr = turboReadU30(buf, p);
        if (!nr || nr[1] >= buf.length) return null;
        const nameIdx = nr[0];
        p = nr[1];
        const kb = buf[p++];
        const kind = kb & 0x0f;
        let typeIdx = 0;
        let val = 0;
        let vindex = 0;
        let vkind = 0;
        if (kind === 0 || kind === 6) {
            let r = turboReadU30(buf, p); if (!r) return null; p = r[1]; // slot_id
            r = turboReadU30(buf, p); if (!r) return null; typeIdx = r[0]; p = r[1];
            r = turboReadU30(buf, p); if (!r) return null; vindex = r[0]; p = r[1];
            if (vindex !== 0) {
                if (p >= buf.length) return null;
                vkind = buf[p++];
            }
        } else if (kind >= 1 && kind <= 3) {
            let r = turboReadU30(buf, p); if (!r) return null; p = r[1]; // disp_id
            r = turboReadU30(buf, p); if (!r) return null; val = r[0]; p = r[1]; // method_idx
        } else if (kind === 4 || kind === 5) {
            let r = turboReadU30(buf, p); if (!r) return null; p = r[1]; // slot_id
            r = turboReadU30(buf, p); if (!r) return null; val = r[0]; p = r[1]; // classi / func_idx
        } else {
            return null;
        }
        if (kb & 0x40) {
            const mr = turboReadU30(buf, p);
            if (!mr) return null;
            const mc = mr[0];
            p = mr[1];
            for (let j = 0; j < mc; j++) {
                const xr = turboReadU30(buf, p);
                if (!xr) return null;
                p = xr[1];
            }
        }
        traits.push({ kind: kind, nameIdx: nameIdx, typeIdx: typeIdx, val: val, vindex: vindex, vkind: vkind });
    }
    return { traits: traits, nextPos: p };
}

function turboWalkAbcOps(code) {
    const ops = [];
    let i = 0;
    while (i < code.length) {
        const pos = i;
        const op = code[i++];
        let arg1 = 0;
        let arg2 = 0;
        let r;
        if (op === 0x24 || op === 0x65) {
            if (i + 1 > code.length) return null;
            arg1 = code[i++];
        } else if (op >= 0x0c && op <= 0x1a) {
            if (i + 3 > code.length) return null;
            i += 3;
        } else if (
            op === 0x04 || op === 0x05 || op === 0x06 || op === 0x08 ||
            op === 0x25 || op === 0x2c || op === 0x2d || op === 0x2e || op === 0x2f || op === 0x31 ||
            op === 0x40 || op === 0x41 || op === 0x42 || op === 0x49 ||
            op === 0x53 || op === 0x55 || op === 0x56 ||
            op === 0x58 || op === 0x59 || op === 0x5a || op === 0x5d || op === 0x5e || op === 0x5f ||
            op === 0x60 || op === 0x61 || op === 0x62 || op === 0x63 ||
            op === 0x66 || op === 0x68 || op === 0x6a || op === 0x6c || op === 0x6d || op === 0x6e || op === 0x6f ||
            op === 0x80 || op === 0x86 ||
            op === 0x92 || op === 0x94 ||
            op === 0xc2 || op === 0xc3 ||
            op === 0xf0 || op === 0xf1 || op === 0xf2
        ) {
            r = turboReadU30(code, i);
            if (!r) return null;
            arg1 = r[0];
            i = r[1];
        } else if (
            op === 0x32 ||
            op === 0x43 || op === 0x44 || op === 0x45 || op === 0x46 ||
            op === 0x4a || op === 0x4c || op === 0x4e || op === 0x4f
        ) {
            r = turboReadU30(code, i);
            if (!r) return null;
            arg1 = r[0];
            i = r[1];
            r = turboReadU30(code, i);
            if (!r) return null;
            arg2 = r[0];
            i = r[1];
        } else if (op === 0xef) {
            if (i + 1 > code.length) return null;
            i++;
            r = turboReadU30(code, i);
            if (!r) return null;
            i = r[1];
            if (i + 1 > code.length) return null;
            i++;
            r = turboReadU30(code, i);
            if (!r) return null;
            i = r[1];
        } else if (
            op === 0x01 || op === 0x02 || op === 0x03 || op === 0x07 || op === 0x09 ||
            op === 0x1c || op === 0x1d || op === 0x1e || op === 0x1f ||
            op === 0x20 || op === 0x21 || op === 0x23 ||
            op === 0x26 || op === 0x27 || op === 0x28 || op === 0x29 || op === 0x2a || op === 0x2b ||
            op === 0x30 || op === 0x47 || op === 0x48 || op === 0x57 || op === 0x64 ||
            (op >= 0x70 && op <= 0x78) ||
            op === 0x82 || op === 0x85 || op === 0x87 ||
            op === 0x90 || op === 0x91 || op === 0x93 || op === 0x95 || op === 0x96 || op === 0x97 ||
            (op >= 0xa0 && op <= 0xb4) ||
            op === 0xc0 || op === 0xc1 ||
            (op >= 0xd0 && op <= 0xd7)
        ) {
            // 0-operand opcode
        } else {
            return null;
        }
        ops.push({ pos: pos, end: i, op: op, arg1: arg1, arg2: arg2 });
    }
    return i === code.length ? ops : null;
}

function turboParseAbc(abc, opts) {
    if (!abc || abc.length < 16) return null;
    const o = opts || {};
    const parseInts = !!o.parseInts;
    const parseInstanceTraits = !!o.parseInstanceTraits;
    const parseClassTraits = !!o.parseClassTraits;
    let p = 4; // minor, major
    let r;

    // int pool
    r = turboReadU30(abc, p); if (!r) return null;
    const ic = r[0]; p = r[1];
    const ints = parseInts ? [0] : null;
    for (let i = 1; i < ic; i++) {
        r = turboReadU30(abc, p); if (!r) return null;
        if (parseInts) ints.push(r[0]);
        p = r[1];
    }
    // uint pool
    r = turboReadU30(abc, p); if (!r) return null;
    const uc = r[0]; p = r[1];
    for (let i = 1; i < uc; i++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
    // double pool
    r = turboReadU30(abc, p); if (!r) return null;
    const dc = r[0]; p = r[1];
    if (dc > 1) {
        p += (dc - 1) * 8;
        if (p > abc.length) return null;
    }

    // string pool
    const strCountPos = p;
    r = turboReadU30(abc, p); if (!r) return null;
    const sc = r[0]; p = r[1];
    const strStart = p;
    const strs = [''];
    for (let i = 1; i < sc; i++) {
        r = turboReadU30(abc, p); if (!r) return null;
        const sl = r[0]; p = r[1];
        if (p + sl > abc.length) return null;
        strs.push(abc.toString('utf8', p, p + sl));
        p += sl;
    }
    const strEnd = p;

    // namespace pool
    r = turboReadU30(abc, p); if (!r) return null;
    const nsc = r[0]; p = r[1];
    const nss = [null];
    for (let i = 1; i < nsc; i++) {
        if (p >= abc.length) return null;
        const kind = abc[p++];
        r = turboReadU30(abc, p); if (!r) return null;
        const nameIdx = r[0]; p = r[1];
        nss.push({ kind: kind, nameIdx: nameIdx, name: strs[nameIdx] || '' });
    }

    // ns_set pool
    r = turboReadU30(abc, p); if (!r) return null;
    const nssc = r[0]; p = r[1];
    for (let i = 1; i < nssc; i++) {
        r = turboReadU30(abc, p); if (!r) return null;
        const c2 = r[0]; p = r[1];
        for (let j = 0; j < c2; j++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
    }

    // multiname pool
    const mnCountPos = p;
    r = turboReadU30(abc, p); if (!r) return null;
    const mnc = r[0]; p = r[1];
    const mnStart = p;
    const mns = [{ kind: 0, nsIdx: 0, nameIdx: 0, ns: '', name: '' }];
    for (let i = 1; i < mnc; i++) {
        if (p >= abc.length) return null;
        const kind = abc[p++];
        let nsIdx = 0;
        let nameIdx = 0;
        let ns = '';
        let name = '';
        if (kind === 7 || kind === 13) {
            r = turboReadU30(abc, p); if (!r) return null; nsIdx = r[0]; p = r[1];
            r = turboReadU30(abc, p); if (!r) return null; nameIdx = r[0]; p = r[1];
            ns = (nss[nsIdx] && nss[nsIdx].name) || '';
            name = strs[nameIdx] || '';
        } else if (kind === 9 || kind === 14) {
            r = turboReadU30(abc, p); if (!r) return null; nameIdx = r[0]; p = r[1];
            r = turboReadU30(abc, p); if (!r) return null; p = r[1];
            name = strs[nameIdx] || '';
        } else if (kind === 15 || kind === 16) {
            r = turboReadU30(abc, p); if (!r) return null; nameIdx = r[0]; p = r[1];
            name = strs[nameIdx] || '';
        } else if (kind === 17 || kind === 18) {
            name = '*';
        } else if (kind === 27 || kind === 28) {
            r = turboReadU30(abc, p); if (!r) return null; p = r[1];
            name = '*';
        } else if (kind === 29) {
            r = turboReadU30(abc, p); if (!r) return null; p = r[1];
            r = turboReadU30(abc, p); if (!r) return null;
            const cnt = r[0]; p = r[1];
            for (let j = 0; j < cnt; j++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
        } else {
            return null;
        }
        mns.push({ kind: kind, nsIdx: nsIdx, nameIdx: nameIdx, ns: ns, name: name });
    }
    const mnEnd = p;

    // method_info
    const methodsCountPos = p;
    r = turboReadU30(abc, p); if (!r) return null;
    const methodsCount = r[0]; p = r[1];
    const methodsCountEnd = p;
    for (let i = 0; i < methodsCount; i++) {
        r = turboReadU30(abc, p); if (!r) return null;
        const pc = r[0]; p = r[1];
        r = turboReadU30(abc, p); if (!r) return null; p = r[1];
        for (let j = 0; j < pc; j++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
        r = turboReadU30(abc, p); if (!r) return null; p = r[1];
        if (p >= abc.length) return null;
        const fl = abc[p++];
        if (fl & 0x08) {
            r = turboReadU30(abc, p); if (!r) return null;
            const oc = r[0]; p = r[1];
            for (let j = 0; j < oc; j++) {
                r = turboReadU30(abc, p); if (!r) return null; p = r[1];
                if (p >= abc.length) return null;
                p++;
            }
        }
        if (fl & 0x80) {
            for (let j = 0; j < pc; j++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
        }
    }
    const methodsEnd = p;

    // metadata
    r = turboReadU30(abc, p); if (!r) return null;
    const mdc = r[0]; p = r[1];
    for (let i = 0; i < mdc; i++) {
        r = turboReadU30(abc, p); if (!r) return null; p = r[1];
        r = turboReadU30(abc, p); if (!r) return null;
        const ic2 = r[0]; p = r[1];
        for (let j = 0; j < ic2 * 2; j++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
    }

    // instances
    r = turboReadU30(abc, p); if (!r) return null;
    const cc = r[0]; p = r[1];
    const instances = [];
    for (let i = 0; i < cc; i++) {
        r = turboReadU30(abc, p); if (!r) return null;
        const nameIdx = r[0]; p = r[1];
        r = turboReadU30(abc, p); if (!r) return null;
        const superIdx = r[0]; p = r[1];
        if (p >= abc.length) return null;
        const fl = abc[p++];
        if (fl & 0x08) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
        r = turboReadU30(abc, p); if (!r) return null;
        const ifc = r[0]; p = r[1];
        for (let j = 0; j < ifc; j++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
        r = turboReadU30(abc, p); if (!r) return null;
        const iinit = r[0]; p = r[1];
        if (parseInstanceTraits) {
            const tr = turboParseAbcTraits(abc, p);
            if (!tr) return null;
            p = tr.nextPos;
            instances.push({ nameIdx: nameIdx, superIdx: superIdx, iinit: iinit, traits: tr.traits });
        } else {
            p = turboSkipAbcTraits(abc, p);
            if (p < 0) return null;
            instances.push({ nameIdx: nameIdx, superIdx: superIdx, iinit: iinit, traits: null });
        }
    }

    // classes
    const classes = [];
    for (let i = 0; i < cc; i++) {
        r = turboReadU30(abc, p); if (!r) return null;
        const cinit = r[0]; p = r[1];
        if (parseClassTraits) {
            const tr = turboParseAbcTraits(abc, p);
            if (!tr) return null;
            p = tr.nextPos;
            classes.push({ cinit: cinit, traits: tr.traits });
        } else {
            p = turboSkipAbcTraits(abc, p);
            if (p < 0) return null;
            classes.push({ cinit: cinit, traits: null });
        }
    }

    // scripts
    r = turboReadU30(abc, p); if (!r) return null;
    const scc = r[0]; p = r[1];
    for (let i = 0; i < scc; i++) {
        r = turboReadU30(abc, p); if (!r) return null; p = r[1];
        p = turboSkipAbcTraits(abc, p);
        if (p < 0) return null;
    }

    // method_bodies
    const bodiesCountPos = p;
    r = turboReadU30(abc, p); if (!r) return null;
    const bodiesCount = r[0]; p = r[1];
    const bodiesCountEnd = p;
    const bodies = [];
    for (let i = 0; i < bodiesCount; i++) {
        const bodyStart = p;
        r = turboReadU30(abc, p); if (!r) return null;
        const mi = r[0]; p = r[1];
        r = turboReadU30(abc, p); if (!r) return null;
        const maxStack = r[0]; p = r[1];
        r = turboReadU30(abc, p); if (!r) return null;
        const localCount = r[0]; p = r[1];
        r = turboReadU30(abc, p); if (!r) return null;
        const initScope = r[0]; p = r[1];
        r = turboReadU30(abc, p); if (!r) return null;
        const maxScope = r[0]; p = r[1];
        const clenPos = p;
        r = turboReadU30(abc, p); if (!r) return null;
        const clen = r[0]; p = r[1];
        const codeStart = p;
        const codeEnd = p + clen;
        if (codeEnd > abc.length) return null;
        p = codeEnd;
        r = turboReadU30(abc, p); if (!r) return null;
        const ec = r[0]; p = r[1];
        for (let j = 0; j < ec; j++) {
            for (let k = 0; k < 5; k++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
        }
        p = turboSkipAbcTraits(abc, p);
        if (p < 0) return null;
        const bodyEnd = p;
        bodies.push({
            mi: mi,
            bodyStart: bodyStart,
            bodyEnd: bodyEnd,
            maxStack: maxStack,
            localCount: localCount,
            initScope: initScope,
            maxScope: maxScope,
            clenPos: clenPos,
            codeStart: codeStart,
            codeEnd: codeEnd,
            ec: ec
        });
    }

    return {
        abc: abc,
        ints: ints,
        strCount: sc,
        strCountPos: strCountPos,
        strStart: strStart,
        strEnd: strEnd,
        strs: strs,
        nss: nss,
        mnCount: mnc,
        mnCountPos: mnCountPos,
        mnStart: mnStart,
        mnEnd: mnEnd,
        mns: mns,
        methodsCountPos: methodsCountPos,
        methodsCountEnd: methodsCountEnd,
        methodsCount: methodsCount,
        methodsEnd: methodsEnd,
        instances: instances,
        classes: classes,
        bodiesCountPos: bodiesCountPos,
        bodiesCountEnd: bodiesCountEnd,
        bodiesCount: bodiesCount,
        bodies: bodies
    };
}

function turboAbcFindQName(parsed, ns, name) {
    const mns = parsed.mns;
    for (let i = 1; i < mns.length; i++) {
        const m = mns[i];
        if (m.kind === 7 && m.ns === ns && m.name === name) return i;
    }
    return -1;
}

function turboCreateAbcEmitter() {
    const parts = [];
    const b = (...xs) => parts.push(Buffer.from(xs));
    const u = (v) => parts.push(turboWriteU30(v));
    const opMn = (op, mn) => { b(op); u(mn); };
    const opMnU = (op, mn, argc) => { b(op); u(mn); u(argc); };
    const s24 = (val) => {
        const buf = Buffer.allocUnsafe(3);
        buf[0] = val & 0xff;
        buf[1] = (val >> 8) & 0xff;
        buf[2] = (val >> 16) & 0xff;
        parts.push(buf);
    };
    return { parts: parts, b: b, u: u, opMn: opMn, opMnU: opMnU, s24: s24, build: () => Buffer.concat(parts) };
}

function turboApplyAbcInPlacePatches(buf, patches) {
    for (let i = 0; i < patches.length; i++) {
        const patch = patches[i];
        const dst = patch.absOff;
        for (let j = 0; j < patch.bytes.length; j++) {
            buf[dst + j] = patch.bytes[j];
        }
    }
}
