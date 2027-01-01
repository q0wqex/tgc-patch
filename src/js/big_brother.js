const uuid = require('uuid');
const Storage = require('../Storage');
const Settings = require('../Settings');
const log = require('../Logger');
const {getUserLocale} = require('get-user-locale');

class BigBrotherController {
    static _instance = null;
    installInfo = {};

    static instance() {
        if (this._instance === null) {
            this._instance = new BigBrotherController();
        }
        return this._instance;
    }

    constructor() {
        this.installInfo = this.getInstallInfo() || this.generateInstallInfo();
        log.info('[tgc-patch][telemetry] disabled dead InfluxDB endpoint (192.168.3.21:8086)');
    }

    writePoint() {
        // Disabled dead internal InfluxDB endpoint (192.168.3.21:8086).
    }

    generateInstallInfo() {
        const info = {};
        const date = new Date();
        info.uuid = uuid.v4();
        info.installationTimestamp = Math.floor(date.getTime() / 1000);
        info.language = getUserLocale();
        info.timezone = -(date.getTimezoneOffset() / 60);
        info.clientVersion = Settings.instance().version();
        Storage.instance().saveLocalJson('installInfo.json', info);
        return info;
    }

    getInstallInfo() {
        return Storage.instance().getLocalJson('installInfo.json');
    }
}

module.exports = BigBrotherController;
