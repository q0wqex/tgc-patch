'use strict';

const assert = require('assert');
const fs = require('fs');
const path = require('path');
const vm = require('vm');
const crypto = require('crypto');

const RUNTIME_DIR = path.join(__dirname, '..', 'src', 'js', 'runtime');

function getRuntimeParts() {
    const files = fs.readdirSync(RUNTIME_DIR).filter((f) => f.endsWith('.js')).sort();
    return files;
}

function readSubstitutedRuntimeBody(opts) {
    const o = Object.assign({
        http2: true,
        autoPrio: true,
        liteDrones: true,
        fixSwfTimers: true,
        muteNotifs: [
            'shop', 'request_sent', 'friend_help', 'invite_result',
            'fireworks', 'snowballs', 'fortune_jackpot', 'rate_limit',
        ],
        editableTransfer: true,
        vkFriendsToken: true,
        bridge: false,
    }, opts || {});

    const parts = getRuntimeParts();
    return parts
        .map((f) => fs.readFileSync(path.join(RUNTIME_DIR, f), 'utf8').replace(/\r\n/g, '\n'))
        .join('\n')
        .replace(/__TURBO_USE_HTTP2__/g, String(o.http2))
        .replace(/__TURBO_AUTO_PRIO__/g, String(o.autoPrio))
        .replace(/__TURBO_LITE_DRONES__/g, String(o.liteDrones))
        .replace(/__TURBO_FIX_SWF_TIMERS__/g, String(o.fixSwfTimers))
        .replace(/__TURBO_MUTE_NOTIFS__/g, JSON.stringify(o.muteNotifs))
        .replace(/__TURBO_EDITABLE_TRANSFER__/g, String(o.editableTransfer))
        .replace(/__TURBO_VK_FRIENDS_TOKEN__/g, String(o.vkFriendsToken))
        .replace(/__TURBO_BRIDGE__/g, String(o.bridge));
}

function createSandbox(timerStubs) {
    const noopTimer = () => ({ unref() {} });
    const sandbox = {
        Buffer,
        console,
        process: { env: {}, platform: 'win32', versions: { node: '12.0.0' }, execPath: 'node' },
        global: {},
        __dirname: __dirname,
        setTimeout: timerStubs ? noopTimer : setTimeout,
        clearTimeout: timerStubs ? () => {} : clearTimeout,
        setInterval: timerStubs ? noopTimer : setInterval,
        clearInterval: timerStubs ? () => {} : clearInterval,
        fs: { existsSync: () => false, mkdirSync: () => {}, readdirSync: () => [], rmdirSync: () => {} },
        path,
        URL: { parse: () => ({}) },
        https: { Agent: function () {}, request: () => ({ on: () => ({}), end: () => {} }) },
        PassThrough: function () { this.end = () => {}; this.on = () => {}; this.pipe = () => {}; },
        log: { info: () => {}, warn: () => {}, error: () => {} },
        app: {
            getPath: () => __dirname,
            on: () => {},
            getAppMetrics: () => [],
            commandLine: { hasSwitch: () => false, getSwitchValue: () => '' },
        },
        protocol: { interceptStreamProtocol: () => {} },
        IpcController: { instance: () => ({ closeBillingWindow: () => {} }) },
        require: (name) => {
            if (name === 'os') return require('os');
            if (name === 'zlib') return require('zlib');
            if (name === 'http2') return null;
            return require(name);
        },
    };
    sandbox.global = sandbox;
    vm.createContext(sandbox);
    return sandbox;
}

function loadRuntime(opts) {
    const body = readSubstitutedRuntimeBody(opts);
    const src =
        "const __rt = (function () {\n'use strict';\n" +
        body +
        "\nreturn {\n" +
        "    turboParseAbc,\n" +
        "    turboWalkAbcOps,\n" +
        "    turboPatchAbcTimers,\n" +
        "    turboPatchAbcAvatarCache,\n" +
        "    turboPatchAbcHideInfoNotifs,\n" +
        "    turboPatchAbcEditableTransfer,\n" +
        "    reimplementProtocols,\n" +
        "    turboSchedulePriorityBoost\n" +
        "};\n})();\n__rt;";
    const sandbox = createSandbox(false);
    return vm.runInContext(src, sandbox, { filename: 'tgc-runtime-bundle.js' });
}

// ============================================================================
// Minimal synthetic ABC binary builder
// ============================================================================

function u30(v) {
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

class AbcBuilder {
    constructor() {
        this.ints = [];
        this.strings = [];
        this.namespaces = []; // { kind, name }
        this.nsSets = [];
        this.multinames = []; // { kind, ... }
        this.methods = []; // { paramTypes, returnType, name, flags }
        this.instances = []; // { name, superName, flags, protectedNs, interfaces, iinit, traits }
        this.classes = []; // { cinit, traits }
        this.scripts = []; // { init, traits }
        this.bodies = []; // { method, maxStack, localCount, initScope, maxScope, code, exceptions, traits }
    }

    addInt(v) {
        this.ints.push(v >>> 0);
        return this.ints.length; // 1-based
    }

    addStr(s) {
        const idx = this.strings.indexOf(s);
        if (idx >= 0) return idx + 1;
        this.strings.push(s);
        return this.strings.length; // 1-based
    }

    addNs(kind, name) {
        const nmIdx = name === '' ? 0 : this.addStr(name);
        const existing = this.namespaces.findIndex((n) => n.kind === kind && n.nmIdx === nmIdx);
        if (existing >= 0) return existing + 1;
        this.namespaces.push({ kind, nmIdx });
        return this.namespaces.length; // 1-based
    }

    addQName(nsName, name, nsKind = 0x16) {
        const nsIdx = this.addNs(nsKind, nsName);
        const nmIdx = this.addStr(name);
        const existing = this.multinames.findIndex((m) => m.kind === 7 && m.nsIdx === nsIdx && m.nmIdx === nmIdx);
        if (existing >= 0) return existing + 1;
        this.multinames.push({ kind: 7, nsIdx, nmIdx });
        return this.multinames.length; // 1-based
    }

    addMethod(paramCount = 0, returnType = 0) {
        const idx = this.methods.length;
        this.methods.push({ paramTypes: new Array(paramCount).fill(0), returnType });
        return idx; // 0-based
    }

    addBody(method, code, opts = {}) {
        const body = {
            method,
            maxStack: opts.maxStack !== undefined ? opts.maxStack : 4,
            localCount: opts.localCount !== undefined ? opts.localCount : 2,
            initScope: opts.initScope !== undefined ? opts.initScope : 1,
            maxScope: opts.maxScope !== undefined ? opts.maxScope : 2,
            code: Buffer.isBuffer(code) ? code : Buffer.from(code),
            exceptions: opts.exceptions || [],
            traits: opts.traits || [],
        };
        this.bodies.push(body);
        return this.bodies.length - 1;
    }

    addClass(nameMn, superMn, iinit, instTraits, cinit, clsTraits) {
        const idx = this.instances.length;
        this.instances.push({ name: nameMn, superName: superMn, iinit, traits: instTraits || [] });
        this.classes.push({ cinit, traits: clsTraits || [] });
        return idx;
    }

    encodeTraits(traits) {
        const parts = [u30(traits.length)];
        for (const t of traits) {
            parts.push(u30(t.name));
            const kind = t.kind & 0x0f;
            parts.push(Buffer.from([t.kind]));
            if (kind === 0 || kind === 6) {
                parts.push(u30(t.slotId || 0), u30(t.typeName || 0), u30(t.vindex || 0));
                if (t.vindex) parts.push(Buffer.from([t.vkind || 0]));
            } else if (kind === 1 || kind === 2 || kind === 3) {
                parts.push(u30(t.dispId || 0), u30(t.method || 0));
            } else if (kind === 4 || kind === 5) {
                parts.push(u30(t.slotId || 0), u30(t.val || 0));
            }
            if (t.kind & 0x40) {
                const md = t.metadata || [];
                parts.push(u30(md.length));
                for (const m of md) parts.push(u30(m));
            }
        }
        return Buffer.concat(parts);
    }

    build() {
        const parts = [Buffer.from([16, 0, 46, 0])]; // minor 16, major 46

        // ints
        parts.push(u30(this.ints.length ? this.ints.length + 1 : 0));
        for (const v of this.ints) parts.push(u30(v));
        // uints
        parts.push(u30(0));
        // doubles
        parts.push(u30(0));
        // strings
        parts.push(u30(this.strings.length ? this.strings.length + 1 : 0));
        for (const s of this.strings) {
            const sb = Buffer.from(s, 'utf8');
            parts.push(u30(sb.length), sb);
        }
        // namespaces
        parts.push(u30(this.namespaces.length ? this.namespaces.length + 1 : 0));
        for (const ns of this.namespaces) {
            parts.push(Buffer.from([ns.kind]), u30(ns.nmIdx));
        }
        // ns_sets
        parts.push(u30(0));
        // multinames
        parts.push(u30(this.multinames.length ? this.multinames.length + 1 : 0));
        for (const m of this.multinames) {
            parts.push(Buffer.from([m.kind]));
            if (m.kind === 7 || m.kind === 13) {
                parts.push(u30(m.nsIdx), u30(m.nmIdx));
            }
        }
        // methods
        parts.push(u30(this.methods.length));
        for (const m of this.methods) {
            parts.push(u30(m.paramTypes.length), u30(m.returnType));
            for (const pt of m.paramTypes) parts.push(u30(pt));
            parts.push(u30(0), Buffer.from([0])); // name=0, flags=0
        }
        // metadata
        parts.push(u30(0));
        // instances
        parts.push(u30(this.instances.length));
        for (const inst of this.instances) {
            parts.push(u30(inst.name), u30(inst.superName), Buffer.from([0]), u30(0), u30(inst.iinit));
            parts.push(this.encodeTraits(inst.traits));
        }
        // classes
        for (const cls of this.classes) {
            parts.push(u30(cls.cinit), this.encodeTraits(cls.traits));
        }
        // scripts
        parts.push(u30(this.scripts.length));
        for (const sc of this.scripts) {
            parts.push(u30(sc.init), this.encodeTraits(sc.traits));
        }
        // method bodies
        parts.push(u30(this.bodies.length));
        for (const b of this.bodies) {
            parts.push(
                u30(b.method),
                u30(b.maxStack),
                u30(b.localCount),
                u30(b.initScope),
                u30(b.maxScope),
                u30(b.code.length),
                b.code,
                u30(b.exceptions.length),
            );
            for (const ex of b.exceptions) {
                for (const val of ex) parts.push(u30(val));
            }
            parts.push(this.encodeTraits(b.traits));
        }
        return Buffer.concat(parts);
    }
}

function sha256(buf) {
    return crypto.createHash('sha256').update(buf).digest('hex');
}

// ============================================================================
// Fixture Builders & Tests
// ============================================================================

function buildTimersAbc() {
    const b = new AbcBuilder();
    b.addNs(0x16, '');
    const mnSetTimeout = b.addQName('flash.utils', 'setTimeout');
    const mCaller = b.addMethod();
    const mClosure = b.addMethod();
    const mFork = b.addMethod();

    // Caller: newfunction(mClosure); findpropstrict(setTimeout); pushbyte 10; callpropvoid(setTimeout, 2); returnvoid
    const callerCode = Buffer.concat([
        Buffer.from([0x40]), u30(mClosure),
        Buffer.from([0x5d]), u30(mnSetTimeout),
        Buffer.from([0x24, 10]),
        Buffer.from([0x4f]), u30(mnSetTimeout), u30(2),
        Buffer.from([0x47]),
    ]);
    // Closure (unguarded, no branch): returnvoid
    const closureCode = Buffer.from([0xd0, 0x30, 0x47]);
    // Fork-bomb: two unconditional setTimeout calls
    const forkCode = Buffer.concat([
        Buffer.from([0x5d]), u30(mnSetTimeout),
        Buffer.from([0x24, 10]),
        Buffer.from([0x24, 20]),
        Buffer.from([0x4f]), u30(mnSetTimeout), u30(2),
        Buffer.from([0x5d]), u30(mnSetTimeout),
        Buffer.from([0x24, 30]),
        Buffer.from([0x24, 40]),
        Buffer.from([0x4f]), u30(mnSetTimeout), u30(2),
        Buffer.from([0x47]),
    ]);

    b.addBody(mCaller, callerCode);
    b.addBody(mClosure, closureCode);
    b.addBody(mFork, forkCode);
    return b.build();
}

function buildAvatarCacheAbc() {
    const b = new AbcBuilder();
    const intIdx = b.addInt(100);
    const mnCls = b.addQName('', 'SkeletonCache');
    const mnObj = b.addQName('', 'Object');
    const mnInt = b.addQName('', 'int');
    const mnMax = b.addQName('', 'MAX_SKEL');
    const mnRem = b.addQName('', 'removeSkeleton');
    const mnPut = b.addQName('', 'put');
    const mnDummy = b.addQName('', 'dummy');
    const mnLen = b.addQName('', 'length');

    const mIinit = b.addMethod();
    const mCinit = b.addMethod();
    const mRem = b.addMethod();
    const mPut = b.addMethod();
    const mDummy = b.addMethod();

    b.addClass(
        mnCls, mnObj, mIinit, [],
        mCinit,
        [
            { kind: 6, name: mnMax, typeName: mnInt, vindex: intIdx, vkind: 3 }, // const MAX_SKEL:int = 100
            { kind: 1, name: mnRem, method: mRem },
            { kind: 1, name: mnPut, method: mPut },
            { kind: 1, name: mnDummy, method: mDummy },
        ]
    );

    const cinitCode = Buffer.concat([
        Buffer.from([0x5e]), u30(mnMax),
        Buffer.from([0x24, 100]),
        Buffer.from([0x68]), u30(mnMax),
        Buffer.from([0x47]),
    ]);
    const putCode = Buffer.concat([
        Buffer.from([0x66]), u30(mnLen),
        Buffer.from([0x60]), u30(mnMax),
        Buffer.from([0x16, 0x01, 0x00, 0x00]), // ifle +1
        Buffer.from([0x47]),
    ]);

    b.addBody(mIinit, Buffer.from([0x47]));
    b.addBody(mCinit, cinitCode);
    b.addBody(mRem, Buffer.from([0x47]));
    b.addBody(mPut, putCode);
    b.addBody(mDummy, Buffer.from([0x47]));
    return b.build();
}

function buildNotifsAbc() {
    const b = new AbcBuilder();
    const sBuddyT = b.addStr('buddyOnlineTitle');
    const sBuddyM = b.addStr('buddyOnlineMessage');
    const sBuy = b.addStr('buyCompleteMessage');
    const sHelp = b.addStr('friendHelpRequestSendedMessage');
    const sTooFreq = b.addStr('tooFrequentlyRequests');
    const sJackpot = b.addStr('JackpotNotificationBg@ui');

    const mnObj = b.addQName('', 'Object');
    const mnNotify = b.addQName('', 'showNotify');
    const mnAddNotif = b.addQName('', 'addNotif');
    const mnConfirm = b.addQName('', 'userConfirm');
    const mnIconType = b.addQName('', 'iconType');
    const mnAlert = b.addQName('', 'showAlert');
    const mnFirework = b.addQName('', 'FireworkExplodeNotification');
    const mnSnowball = b.addQName('', 'BigSnowballNotification');
    const mnJackpotPanel = b.addQName('', 'JackpotPanel');
    const mnHelper = b.addQName('', 'helper');

    const mIinit = b.addMethod();
    const mCinit = b.addMethod();
    const mBuddy = b.addMethod();
    const mShop = b.addMethod();
    const mConfirm = b.addMethod();
    const mHelp = b.addMethod();
    const mInvite = b.addMethod();
    const mPanels = b.addMethod();
    const mRate = b.addMethod();
    const mJpInit = b.addMethod();
    const mJpCinit = b.addMethod();

    b.addClass(mnJackpotPanel, mnObj, mJpInit, [], mJpCinit, []);
    b.addClass(mnObj, mnObj, mIinit, [], mCinit, []);

    // buddyOnlineTitle + buddyOnlineMessage -> discovers notifyMn
    b.addBody(mBuddy, Buffer.concat([
        Buffer.from([0x2c]), u30(sBuddyT),
        Buffer.from([0x2c]), u30(sBuddyM),
        Buffer.from([0x4f]), u30(mnNotify), u30(2),
        Buffer.from([0x47]),
    ]));
    // shop string-keyed notify call
    b.addBody(mShop, Buffer.concat([
        Buffer.from([0x2c]), u30(sBuy),
        Buffer.from([0x2c]), u30(sBuy),
        Buffer.from([0x4f]), u30(mnNotify), u30(2),
        Buffer.from([0x47]),
    ]));
    // request_sent (userConfirm)
    b.addBody(mConfirm, Buffer.concat([
        Buffer.from([0x4f]), u30(mnConfirm), u30(3),
        Buffer.from([0xd0]),
        Buffer.from([0x2c]), u30(sBuddyT),
        Buffer.from([0x2c]), u30(sBuddyM),
        Buffer.from([0x4f]), u30(mnNotify), u30(2),
        Buffer.from([0x47]),
    ]));
    // friend_help -> discovers addNotifMn
    b.addBody(mHelp, Buffer.concat([
        Buffer.from([0x2c]), u30(sHelp),
        Buffer.from([0x4f]), u30(mnAddNotif), u30(1),
        Buffer.from([0x47]),
    ]));
    // invite_result
    b.addBody(mInvite, Buffer.concat([
        Buffer.from([0xd0, 0x66]), u30(mnIconType),
        Buffer.from([0x46]), u30(mnHelper), u30(3),
        Buffer.from([0x4f]), u30(mnAddNotif), u30(1),
        Buffer.from([0x47]),
    ]));
    // JackpotPanel iinit references JackpotNotificationBg@ui
    b.addBody(mJpInit, Buffer.concat([
        Buffer.from([0x2c]), u30(sJackpot),
        Buffer.from([0x47]),
    ]));
    b.addBody(mJpCinit, Buffer.from([0x47]));
    // Constructed panel enqueue calls
    b.addBody(mPanels, Buffer.concat([
        Buffer.from([0x4a]), u30(mnFirework), u30(0),
        Buffer.from([0x4f]), u30(mnAddNotif), u30(1),
        Buffer.from([0x4a]), u30(mnSnowball), u30(0),
        Buffer.from([0x4f]), u30(mnAddNotif), u30(1),
        Buffer.from([0x4a]), u30(mnJackpotPanel), u30(0),
        Buffer.from([0x4f]), u30(mnAddNotif), u30(1),
        Buffer.from([0x47]),
    ]));
    // rate_limit
    b.addBody(mRate, Buffer.concat([
        Buffer.from([0x2c]), u30(sTooFreq),
        Buffer.from([0x2c]), u30(sTooFreq),
        Buffer.from([0x4f]), u30(mnAlert), u30(2),
        Buffer.from([0x47]),
    ]));
    b.addBody(mIinit, Buffer.from([0x47]));
    b.addBody(mCinit, Buffer.from([0x47]));

    return b.build();
}

function buildEditableTransferAbc() {
    const b = new AbcBuilder();
    const sBg = b.addStr('TransferResourceNumericStepperBg@ui');
    b.addStr('0-9');
    b.addStr('');

    const mnObj = b.addQName('', 'Object');
    const mnBase = b.addQName('', 'BaseStepper');
    const mnSub = b.addQName('', 'TransferStepper');
    const mnDrawBg = b.addQName('', 'drawNumericStepperBg');
    const mnCreateLabel = b.addQName('', 'createStepperLabel');
    const mnValObj = b.addQName('', '_value');

    // Required QNames
    b.addQName('flash.text', 'TextField');
    b.addQName('flash.text', 'TextFieldType');
    b.addQName('', 'INPUT');
    b.addQName('flash.text', 'TextFieldAutoSize');
    b.addQName('', 'NONE');
    b.addQName('flash.events', 'Event');
    b.addQName('', 'CHANGE');
    b.addQName('flash.events', 'FocusEvent');
    b.addQName('', 'FOCUS_OUT');
    b.addQName('', 'type');
    b.addQName('', 'restrict');
    b.addQName('', 'maxChars');
    b.addQName('', 'selectable');
    b.addQName('', 'mouseEnabled');
    b.addQName('', 'multiline');
    b.addQName('', 'wordWrap');
    b.addQName('', 'autoSize');
    b.addQName('', 'width');
    b.addQName('', 'height');
    b.addQName('', 'addEventListener');
    b.addQName('', 'currentTarget');
    b.addQName('', 'parent');
    b.addQName('', 'text');
    b.addQName('', 'parseInt');
    b.addQName('', 'isNaN');
    b.addQName('', 'maxValue');
    const mnValue = b.addQName('', 'value');
    b.addQName('', 'void');

    const mBaseIinit = b.addMethod();
    const mBaseCinit = b.addMethod();
    const mGetValue = b.addMethod();
    const mSubIinit = b.addMethod();
    const mSubCinit = b.addMethod();
    const mDrawBg = b.addMethod();
    const mCreateLabel = b.addMethod();

    b.addClass(
        mnBase, mnObj, mBaseIinit,
        [{ kind: 2, name: mnValue, method: mGetValue }],
        mBaseCinit, []
    );
    b.addClass(
        mnSub, mnBase, mSubIinit,
        [
            { kind: 1, name: mnDrawBg, method: mDrawBg },
            { kind: 1, name: mnCreateLabel, method: mCreateLabel },
        ],
        mSubCinit, []
    );

    b.addBody(mBaseIinit, Buffer.from([0x47]));
    b.addBody(mBaseCinit, Buffer.from([0x47]));
    // getlocal_0 pushscope getlocal_0 getproperty _value getproperty value returnvalue
    b.addBody(mGetValue, Buffer.concat([
        Buffer.from([0xd0, 0x30, 0xd0, 0x66]), u30(mnValObj),
        Buffer.from([0x66]), u30(mnValue),
        Buffer.from([0x48]),
    ]));
    b.addBody(mSubIinit, Buffer.from([0x47]));
    b.addBody(mSubCinit, Buffer.from([0x47]));
    b.addBody(mDrawBg, Buffer.concat([Buffer.from([0x2c]), u30(sBg), Buffer.from([0x47])]));
    b.addBody(mCreateLabel, Buffer.from([0xd0, 0x30, 0x20, 0xd5, 0xd1, 0x48]), { initScope: 2, maxScope: 3 });
    return b.build();
}

function runSuite() {
    const rt = loadRuntime();

    // 1) Timers + fork-bomb + idempotency
    const timersSrc = buildTimersAbc();
    const timersRes = rt.turboPatchAbcTimers(timersSrc);
    assert(timersRes, 'turboPatchAbcTimers must return a patch result');
    assert.strictEqual(timersRes.closuresFixed, 1, 'expected 1 guarded closure');
    assert.strictEqual(timersRes.forksFixed, 1, 'expected 1 removed fork-bomb');
    assert(timersRes.buf.indexOf('stage') >= 0, 'expected stage string added');
    // Idempotency: second run returns null
    const timersRes2 = rt.turboPatchAbcTimers(timersRes.buf);
    assert.strictEqual(timersRes2, null, 'turboPatchAbcTimers must be idempotent');

    // 2) Avatar cache limit
    const avSrc = buildAvatarCacheAbc();
    const avRes = rt.turboPatchAbcAvatarCache(avSrc, 6);
    assert(avRes, 'turboPatchAbcAvatarCache must return a patch result');
    assert.strictEqual(avRes.origLimit, 100);
    assert.strictEqual(avRes.newLimit, 6);
    assert.strictEqual(avRes.cinitPatched, true);
    assert.strictEqual(avRes.patches.length, 2);

    // 3) Hide info notifications
    const nfSrc = buildNotifsAbc();
    const nfRes = rt.turboPatchAbcHideInfoNotifs(nfSrc);
    assert(nfRes, 'turboPatchAbcHideInfoNotifs must return a patch result');
    assert.strictEqual(nfRes.patches.length, 8, 'expected 8 muted notification call sites');

    // 4) Editable transfer
    const trSrc = buildEditableTransferAbc();
    const trRes = rt.turboPatchAbcEditableTransfer(trSrc);
    assert(trRes, 'turboPatchAbcEditableTransfer must return a patch result');
    assert(trRes.abc.length > trSrc.length, 'expected expanded ABC buffer');

    // Verify every method body in the patched EditableTransfer ABC parses cleanly with turboWalkAbcOps
    if (typeof rt.turboParseAbc === 'function') {
        const parsed = rt.turboParseAbc(trRes.abc, { parseInstanceTraits: true });
        assert(parsed, 'patched EditableTransfer ABC must re-parse cleanly');
        assert.strictEqual(parsed.methodsCount, 9);
        assert.strictEqual(parsed.bodiesCount, 9);
        for (const body of parsed.bodies) {
            const ops = rt.turboWalkAbcOps(trRes.abc.slice(body.codeStart, body.codeEnd));
            assert(ops, 'body ' + body.mi + ' ops must parse cleanly');
        }
    }

    const digest = {
        timers: { len: timersRes.buf.length, sha: sha256(timersRes.buf) },
        avatar: { patches: avRes.patches, sha: sha256(Buffer.from(JSON.stringify(avRes.patches))) },
        notifs: { patches: nfRes.patches, sha: sha256(Buffer.from(JSON.stringify(nfRes.patches))) },
        transfer: { len: trRes.abc.length, sha: sha256(trRes.abc) },
    };

    const plain = JSON.parse(JSON.stringify(digest));
    if (process.argv.includes('--print-golden')) {
        console.log(JSON.stringify(plain, null, 2));
        return;
    }

    const goldenPath = path.join(__dirname, 'abc_golden.json');
    if (fs.existsSync(goldenPath)) {
        const golden = JSON.parse(fs.readFileSync(goldenPath, 'utf8'));
        assert.deepStrictEqual(plain.timers, golden.timers, 'timers golden mismatch');
        assert.deepStrictEqual(plain.avatar, golden.avatar, 'avatar golden mismatch');
        assert.deepStrictEqual(plain.notifs, golden.notifs, 'notifs golden mismatch');
        assert.deepStrictEqual(plain.transfer, golden.transfer, 'transfer golden mismatch');
    }

    console.log('abc_runtime_test OK:', JSON.stringify({
        timersSha: digest.timers.sha.slice(0, 12),
        avatarPatches: digest.avatar.patches.length,
        notifsPatches: digest.notifs.patches.length,
        transferSha: digest.transfer.sha.slice(0, 12),
    }));
}

function testNotifsMultinameKind9() {
    // Build an ABC containing a kind=9 (Multiname) reference to FireworkExplodeNotification.
    const rt = loadRuntime({ muteNotifs: ['fireworks', 'friend_help'] });
    const sBuddyT = 'buddyOnlineTitle';
    const sBuddyM = 'buddyOnlineMessage';
    const sHelp = 'friendHelpRequestSendedMessage';
    const sFirework = 'FireworkExplodeNotification';
    const strs = [sBuddyT, sBuddyM, sHelp, sFirework, 'showNotify', 'addNotif'];
    // ns: 1=public("")
    const parts = [Buffer.from([16, 0, 46, 0])];
    parts.push(u30(0), u30(0), u30(0)); // ints, uints, doubles
    parts.push(u30(strs.length + 1));
    for (const s of strs) {
        const sb = Buffer.from(s, 'utf8');
        parts.push(u30(sb.length), sb);
    }
    parts.push(u30(2), Buffer.from([0x16]), u30(0)); // 1 namespace: public ""
    parts.push(u30(2), u30(1), u30(1)); // 1 ns_set: [ns 1]
    // multinames: 1=QName(showNotify), 2=QName(addNotif), 3=Multiname(kind=9, FireworkExplodeNotification, ns_set=1)
    parts.push(u30(4));
    parts.push(Buffer.from([7]), u30(1), u30(5));
    parts.push(Buffer.from([7]), u30(1), u30(6));
    parts.push(Buffer.from([9]), u30(4), u30(1));
    // 3 methods
    parts.push(u30(3));
    for (let i = 0; i < 3; i++) parts.push(u30(0), u30(0), u30(0), Buffer.from([0]));
    // metadata, instances, classes, scripts
    parts.push(u30(0), u30(0), u30(0));
    // 3 method bodies
    const makeBody = (mi, code) => Buffer.concat([
        u30(mi), u30(4), u30(2), u30(1), u30(2), u30(code.length), code, u30(0), u30(0),
    ]);
    parts.push(u30(3));
    parts.push(makeBody(0, Buffer.from([0x2c, 1, 0x2c, 2, 0x4f, 1, 2, 0x47]))); // notifyMn=1
    parts.push(makeBody(1, Buffer.from([0x2c, 3, 0x4f, 2, 1, 0x47]))); // addNotifMn=2
    parts.push(makeBody(2, Buffer.from([0x4a, 3, 0, 0x4f, 2, 1, 0x47]))); // constructprop Multiname(3) -> addNotif(2)
    const abc = Buffer.concat(parts);
    const res = rt.turboPatchAbcHideInfoNotifs(abc);
    assert(res, 'Multiname (kind=9) firework notification must be patched');
    assert.strictEqual(res.patches.length, 2, 'expected friend_help + kind=9 firework call sites muted');
    console.log('notifs_multiname_kind9_test OK');
}

function testRuntimeIsolation() {
    const body = readSubstitutedRuntimeBody();
    const src =
        "/* TGC_TURBO_PATCH_PROTO */\n" +
        "const { reimplementProtocols, turboSchedulePriorityBoost } = (function () {\n" +
        "'use strict';\n" +
        body +
        "\nglobal.__turboClearCache = turboClearCacheNow;\n" +
        "return {\n" +
        "    reimplementProtocols: reimplementProtocols,\n" +
        "    turboSchedulePriorityBoost: turboSchedulePriorityBoost\n" +
        "};\n})();\n";
    const sandbox = createSandbox(true);
    vm.runInContext(src, sandbox, { filename: 'tgc-runtime-iife.js' });

    assert.strictEqual(vm.runInContext('typeof reimplementProtocols', sandbox), 'function');
    assert.strictEqual(vm.runInContext('typeof turboSchedulePriorityBoost', sandbox), 'function');
    assert.strictEqual(typeof sandbox.global.__turboClearCache, 'function');

    const leaked = [
        'turboParseAbc',
        'turboWalkAbcOps',
        'turboPatchAbcTimers',
        'turboPatchAbcAvatarCache',
        'turboPatchAbcHideInfoNotifs',
        'turboPatchAbcEditableTransfer',
        'turboStats',
        'turboCacheIndex',
        'turboClearCacheNow',
        'TURBO_USE_HTTP2',
        'TURBO_BRIDGE',
        'turboBridgeAgent',
        'turboBridgeDestroyAgent',
        'turboBridgeGetPort',
        'turboBridgeProxy',
        'turboBridgeTransformSwf',
    ];
    for (const sym of leaked) {
        assert.strictEqual(
            vm.runInContext('typeof ' + sym, sandbox),
            'undefined',
            'internal symbol leaked from IIFE: ' + sym
        );
    }

    vm.runInContext('reimplementProtocols(); turboSchedulePriorityBoost(); global.__turboClearCache();', sandbox);
    console.log('runtime_isolation_test OK');
}

function readStreamToBuffer(stream) {
    return new Promise((resolve, reject) => {
        const chunks = [];
        stream.on('data', (c) => chunks.push(c));
        stream.on('error', reject);
        stream.on('end', () => resolve(Buffer.concat(chunks)));
    });
}

function loadBridgeRuntime(bridgeEnabled, userDataDir) {
    const http = require('http');
    const os = require('os');
    const urlMod = require('url');
    const { PassThrough } = require('stream');
    const body = readSubstitutedRuntimeBody({ bridge: bridgeEnabled });
    const src =
        "const __br = (function () {\n'use strict';\n" +
        body +
        "\nreturn {\n" +
        "    turboBridgeIsProxyUrl,\n" +
        "    turboBridgeGetPort,\n" +
        "    turboBridgeDropCache,\n" +
        "    turboBridgeProxy,\n" +
        "    turboBridgeTransformSwf\n" +
        "};\n})();\n__br;";
    const sandbox = {
        Buffer,
        console,
        process: {
            env: {},
            platform: process.platform,
            kill: process.kill.bind(process),
            versions: { node: '12.0.0' },
            execPath: 'node',
        },
        global: {},
        __dirname: __dirname,
        setTimeout,
        clearTimeout,
        setInterval,
        clearInterval,
        fs,
        path,
        URL: urlMod,
        https: { Agent: function () {}, request: () => ({ on: () => ({}), end: () => {} }) },
        PassThrough,
        log: { info: () => {}, warn: () => {}, error: () => {} },
        app: {
            getPath: () => userDataDir || os.tmpdir(),
            on: () => {},
            getAppMetrics: () => [],
            commandLine: { hasSwitch: () => false, getSwitchValue: () => '' },
        },
        protocol: { interceptStreamProtocol: () => {} },
        IpcController: { instance: () => ({ closeBillingWindow: () => {} }) },
        require: (name) => {
            if (name === 'os') return os;
            if (name === 'zlib') return require('zlib');
            if (name === 'http') return http;
            if (name === 'http2') return null;
            return require(name);
        },
    };
    sandbox.global = sandbox;
    vm.createContext(sandbox);
    return vm.runInContext(src, sandbox, { filename: 'tgc-bridge-runtime-test.js' });
}

async function testBridgeRuntime() {
    const http = require('http');
    const os = require('os');

    // Disabled bridge: URL detection must stay false
    const disabled = loadBridgeRuntime(false, os.tmpdir());
    assert.strictEqual(disabled.turboBridgeIsProxyUrl('https://tgc-clicker.local/api/poll'), false);
    assert.strictEqual(disabled.turboBridgeIsProxyUrl('https://cdn-sp.tortugasocial.com/__tgc_clicker__/api/poll'), false);

    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'tgc-bridge-test-'));
    const manifestPath = path.join(tmpDir, 'tgc-bridge.json');
    let server = null;
    try {
        const br = loadBridgeRuntime(true, tmpDir);
        assert.strictEqual(br.turboBridgeIsProxyUrl('https://tgc-clicker.local/api/poll'), true);
        assert.strictEqual(br.turboBridgeIsProxyUrl('https://tgc-bridge.local/api/ping'), true);
        assert.strictEqual(br.turboBridgeIsProxyUrl('https://cdn-sp.tortugasocial.com/__tgc_clicker__/api/poll'), true);
        assert.strictEqual(br.turboBridgeIsProxyUrl('https://cdn-sp.tortugasocial.com/app/__tgc_bridge__/api/poll'), true);
        assert.strictEqual(br.turboBridgeIsProxyUrl('https://cdn-sp.tortugasocial.com/app/pnz-city_1.swf'), false);

        const transformedPayload = Buffer.from('FWS\x0aTRANSFORMED_SWF_PAYLOAD_BYTES');
        server = http.createServer((req, res) => {
            if (req.url === '/crossdomain.xml') {
                res.writeHead(200, { 'content-type': 'text/x-cross-domain-policy' });
                res.end('<cross-domain-policy/>');
                return;
            }
            if (req.url === '/api/poll?x=1' && req.method === 'GET') {
                res.writeHead(200, { 'content-type': 'application/json' });
                res.end(JSON.stringify({ ok: true, url: req.url }));
                return;
            }
            if (req.url === '/api/click' && req.method === 'POST') {
                const chunks = [];
                req.on('data', (c) => chunks.push(c));
                req.on('end', () => {
                    res.writeHead(200, { 'content-type': 'application/json' });
                    res.end(JSON.stringify({
                        ok: true,
                        body: Buffer.concat(chunks).toString('utf8'),
                        ct: req.headers['content-type'] || '',
                    }));
                });
                return;
            }
            if (req.url.startsWith('/api/transform-swf?rel=ok')) {
                res.writeHead(200, { 'content-type': 'application/octet-stream' });
                res.end(transformedPayload);
                return;
            }
            if (req.url.startsWith('/api/transform-swf?rel=skip')) {
                res.writeHead(204);
                res.end();
                return;
            }
            res.writeHead(404);
            res.end();
        });

        await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
        let serverConnections = 0;
        let lastSock = null;
        server.on('connection', (sock) => {
            serverConnections += 1;
            lastSock = sock;
        });
        const port = server.address().port;
        fs.writeFileSync(manifestPath, JSON.stringify({ port, pid: process.pid, version: 1 }));

        // crossdomain.xml
        const xdResp = await new Promise((resolve) =>
            br.turboBridgeProxy({ url: 'https://tgc-clicker.local/crossdomain.xml', method: 'GET' }, resolve)
        );
        assert.strictEqual(xdResp.statusCode, 200);
        const xdBody = (await readStreamToBuffer(xdResp.data)).toString('utf8');
        assert.ok(xdBody.includes('cross-domain-policy'));

        // Nested __tgc_clicker__ path normalization
        const getResp = await new Promise((resolve) =>
            br.turboBridgeProxy({ url: 'https://cdn-sp.tortugasocial.com/app/__tgc_clicker__/api/poll?x=1', method: 'GET' }, resolve)
        );
        assert.strictEqual(getResp.statusCode, 200);
        const getJson = JSON.parse((await readStreamToBuffer(getResp.data)).toString('utf8'));
        assert.deepStrictEqual(getJson, { ok: true, url: '/api/poll?x=1' });
        const connBefore = serverConnections;

        // POST forwarding with uploadData (should reuse keep-alive socket)
        const postResp = await new Promise((resolve) =>
            br.turboBridgeProxy({
                url: 'https://tgc-clicker.local/api/click',
                method: 'POST',
                headers: { 'content-type': 'application/json' },
                uploadData: [{ bytes: Buffer.from('{"id":1}') }],
            }, resolve)
        );
        assert.strictEqual(postResp.statusCode, 200);
        const postJson = JSON.parse((await readStreamToBuffer(postResp.data)).toString('utf8'));
        assert.deepStrictEqual(postJson, { ok: true, body: '{"id":1}', ct: 'application/json' });

        // Second GET should reuse the same keep-alive socket
        const getResp2 = await new Promise((resolve) =>
            br.turboBridgeProxy({ url: 'https://tgc-clicker.local/api/poll?x=1', method: 'GET' }, resolve)
        );
        assert.strictEqual(getResp2.statusCode, 200);
        const getJson2 = JSON.parse((await readStreamToBuffer(getResp2.data)).toString('utf8'));
        assert.deepStrictEqual(getJson2, { ok: true, url: '/api/poll?x=1' });
        assert.strictEqual(serverConnections, connBefore, 'expected keep-alive socket reuse');

        // Stale keep-alive socket retry
        if (lastSock && !lastSock.destroyed) {
            lastSock.destroy();
        }
        await new Promise((resolve) => setTimeout(resolve, 20));
        const retryResp = await new Promise((resolve) =>
            br.turboBridgeProxy({ url: 'https://tgc-clicker.local/api/poll?x=1', method: 'GET' }, resolve)
        );
        assert.strictEqual(retryResp.statusCode, 200);
        const retryJson = JSON.parse((await readStreamToBuffer(retryResp.data)).toString('utf8'));
        assert.deepStrictEqual(retryJson, { ok: true, url: '/api/poll?x=1' });

        // transformSwf: 200 replaces buffer, 204 keeps original
        const rawSwf = Buffer.from('CWS\x0aORIGINAL_SWF_PAYLOAD_BYTES');
        const outOk = await new Promise((resolve) => br.turboBridgeTransformSwf(rawSwf, 'ok', resolve));
        assert.ok(outOk.equals(transformedPayload));
        const outSkip = await new Promise((resolve) => br.turboBridgeTransformSwf(rawSwf, 'skip', resolve));
        assert.ok(outSkip.equals(rawSwf));

        // Dead PID in manifest -> port 0, noop reply, pass-through SWF
        fs.writeFileSync(manifestPath, JSON.stringify({ port, pid: 99999999, version: 1 }));
        assert.strictEqual(br.turboBridgeGetPort(true), 0);
        const deadResp = await new Promise((resolve) =>
            br.turboBridgeProxy({ url: 'https://tgc-clicker.local/api/poll', method: 'GET' }, resolve)
        );
        assert.strictEqual((await readStreamToBuffer(deadResp.data)).toString('utf8'), '{"action":"noop"}');
        const deadSwf = await new Promise((resolve) => br.turboBridgeTransformSwf(rawSwf, 'ok', resolve));
        assert.ok(deadSwf.equals(rawSwf));

        // Connection refused -> callback invoked exactly once with rawBuf
        br.turboBridgeDropCache();
        if (typeof server.closeAllConnections === 'function') server.closeAllConnections();
        await new Promise((resolve) => server.close(resolve));
        server = null;
        fs.writeFileSync(manifestPath, JSON.stringify({ port, pid: process.pid, version: 1 }));
        let calls = 0;
        const refusedSwf = await new Promise((resolve) => {
            br.turboBridgeTransformSwf(rawSwf, 'ok', (buf) => {
                calls += 1;
                resolve(buf);
            });
        });
        assert.strictEqual(calls, 1);
        assert.ok(refusedSwf.equals(rawSwf));
    } finally {
        if (server) {
            if (typeof server.closeAllConnections === 'function') server.closeAllConnections();
            await new Promise((resolve) => server.close(resolve));
        }
        try {
            fs.rmSync(tmpDir, { recursive: true, force: true });
        } catch (_) {}
    }

    console.log('bridge_runtime_test OK');
}

runSuite();
testNotifsMultinameKind9();
testRuntimeIsolation();
testBridgeRuntime().catch((err) => {
    console.error(err);
    process.exit(1);
});
