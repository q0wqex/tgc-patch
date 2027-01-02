const turboBoostedPids = new Set();
function turboSchedulePriorityBoost() {
    if (process.platform !== 'win32') {
        return;
    }
    if (!TURBO_AUTO_PRIO || !turboOs || !turboOs.setPriority || !turboOs.constants || !turboOs.constants.priority) {
        return;
    }
    const PRIO_HIGH = turboOs.constants.priority.PRIORITY_HIGH;
    const PRIO_ABOVE = turboOs.constants.priority.PRIORITY_ABOVE_NORMAL;

    function boostNow() {
        try {
            const metrics = app.getAppMetrics();
            for (let i = 0; i < metrics.length; i++) {
                const m = metrics[i];
                if (!m || !m.pid || turboBoostedPids.has(m.pid)) continue;
                if (m.type === 'Pepper Plugin') {
                    try {
                        turboOs.setPriority(m.pid, PRIO_HIGH);
                        turboBoostedPids.add(m.pid);
                        log.info('[tgc-patch][prio] Pepper Plugin pid=' + m.pid + ' -> High');
                    } catch (err) {
                        turboBoostedPids.add(m.pid);
                        log.warn('[tgc-patch][prio] Pepper Plugin pid=' + m.pid + ' failed: ' + (err && err.message));
                    }
                } else if (m.type === 'GPU') {
                    try {
                        turboOs.setPriority(m.pid, PRIO_ABOVE);
                        turboBoostedPids.add(m.pid);
                        log.info('[tgc-patch][prio] GPU pid=' + m.pid + ' -> AboveNormal');
                    } catch (err) {
                        turboBoostedPids.add(m.pid);
                        log.warn('[tgc-patch][prio] GPU pid=' + m.pid + ' failed: ' + (err && err.message));
                    }
                }
            }
        } catch (_) {}
    }

    boostNow();
    [3000, 8000, 15000].forEach((ms) => {
        const t = setTimeout(boostNow, ms);
        if (t.unref) t.unref();
    });
    const iv = setInterval(boostNow, 20000);
    if (iv.unref) iv.unref();
}

