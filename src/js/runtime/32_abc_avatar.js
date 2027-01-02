function turboPatchAbcAvatarCache(abc, limit) {
    if (!abc || abc.length < 16) return null;
    if (abc.indexOf('removeSkeleton') < 0) return null;
    const parsed = turboParseAbc(abc, { parseInts: true, parseClassTraits: true });
    if (!parsed) return null;

    const { ints, strs, mns, classes, bodies } = parsed;
    let remSkelStrIdx = -1;
    let intStrIdx = -1;
    let lengthStrIdx = -1;
    for (let i = 1; i < strs.length; i++) {
        const s = strs[i];
        if (s === 'removeSkeleton' && remSkelStrIdx < 0) remSkelStrIdx = i;
        else if (s === 'int' && intStrIdx < 0) intStrIdx = i;
        else if (s === 'length' && lengthStrIdx < 0) lengthStrIdx = i;
    }
    if (remSkelStrIdx < 0 || lengthStrIdx < 0) return null;

    const mnNameIdx = (idx) => (idx < mns.length ? mns[idx].nameIdx : 0);

    let target = null;
    for (let i = 0; i < classes.length; i++) {
        const cls = classes[i];
        let hasRemoveSkeleton = false;
        const intConsts = [];
        const staticMethods = [];
        for (let t = 0; t < cls.traits.length; t++) {
            const tr = cls.traits[t];
            if (tr.kind === 0 || tr.kind === 6) {
                if (intStrIdx >= 0 && mnNameIdx(tr.typeIdx) === intStrIdx) {
                    const val = (tr.vkind === 3 && tr.vindex < ints.length) ? ints[tr.vindex] : -1;
                    intConsts.push({ mnIdx: tr.nameIdx, val: val });
                }
            } else if (tr.kind >= 1 && tr.kind <= 3) {
                if (tr.kind === 1) {
                    staticMethods.push(tr.val);
                    if (mnNameIdx(tr.nameIdx) === remSkelStrIdx) {
                        hasRemoveSkeleton = true;
                    }
                }
            }
        }
        if (hasRemoveSkeleton && intConsts.length >= 1 && staticMethods.length >= 3) {
            let chosen = null;
            for (let j = 0; j < intConsts.length; j++) {
                if (intConsts[j].val >= 20 && intConsts[j].val <= 1000) {
                    chosen = intConsts[j];
                    break;
                }
            }
            if (!chosen && intConsts.length === 1) chosen = intConsts[0];
            if (chosen) {
                target = {
                    cinit: cls.cinit,
                    constMnIdx: chosen.mnIdx,
                    origLimit: chosen.val,
                    staticMethodSet: new Set(staticMethods)
                };
            }
        }
    }
    if (!target) return null;

    const patches = [];
    let cinitPatched = false;
    let putPatched = false;
    let origLimit = target.origLimit > 0 ? target.origLimit : 100;

    for (let i = 0; i < bodies.length; i++) {
        const b = bodies[i];
        if (b.mi !== target.cinit && !target.staticMethodSet.has(b.mi)) continue;
        const code = abc.slice(b.codeStart, b.codeEnd);
        const ops = turboWalkAbcOps(code);
        if (!ops) continue;

        if (b.mi === target.cinit) {
            for (let k = 0; k <= ops.length - 3; k++) {
                if (
                    ops[k].op === 0x5e && ops[k].arg1 === target.constMnIdx &&
                    ops[k + 1].op === 0x24 && ops[k + 1].arg1 > limit &&
                    ops[k + 2].op === 0x68 && ops[k + 2].arg1 === target.constMnIdx
                ) {
                    origLimit = ops[k + 1].arg1;
                    patches.push({ absOff: b.codeStart + ops[k + 1].pos + 1, bytes: [limit] });
                    cinitPatched = true;
                }
            }
        }
        if (target.staticMethodSet.has(b.mi)) {
            for (let k = 0; k <= ops.length - 3; k++) {
                if (
                    ops[k].op === 0x66 && mnNameIdx(ops[k].arg1) === lengthStrIdx &&
                    ops[k + 1].op === 0x60 && ops[k + 1].arg1 === target.constMnIdx &&
                    (ops[k + 2].op === 0x0e || ops[k + 2].op === 0x16)
                ) {
                    const len = ops[k + 1].end - ops[k + 1].pos;
                    if (len >= 2) {
                        const rep = new Array(len);
                        rep[0] = 0x24;
                        rep[1] = limit;
                        for (let z = 2; z < len; z++) rep[z] = 0x02;
                        patches.push({ absOff: b.codeStart + ops[k + 1].pos, bytes: rep });
                        putPatched = true;
                    }
                }
            }
        }
    }

    if (!putPatched) return null;
    return { patches: patches, origLimit: origLimit, newLimit: limit, cinitPatched: cinitPatched };
}
