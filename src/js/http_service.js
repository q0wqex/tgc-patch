const https = require("https");
const http = require("http");
const URL = require("url");
const log = require('../Logger');

class HttpService {
    static getRequest(url, params) {
        return new Promise(function (resolve, reject) {
            const paramsString = HttpService.toPostData(params || {});
            const urlInfo = URL.parse(url);
            const isHttps = urlInfo.protocol !== 'http:';
            const client = isHttps ? https : http;
            const sep = urlInfo.path && urlInfo.path.indexOf('?') >= 0 ? '&' : '?';
            const options = {
                host: urlInfo.hostname,
                port: urlInfo.port,
                path: (urlInfo.path || '/') + (paramsString ? sep + paramsString : '')
            };

            client.get(options, (resp) => {
                const chunks = [];
                resp.on('data', (chunk) => chunks.push(chunk));
                resp.on('end', () => resolve(Buffer.concat(chunks)));
                resp.on('error', (err) => {
                    log.info("http response error: " + err.message);
                    reject(err);
                });
            }).on("error", (err) => {
                log.info("http request error: " + err.message);
                reject(new Error('Network Error ' + JSON.stringify(err)));
            });
        });
    }

    static postRequest(url, params = {}, headers = {}) {
        const paramsString = HttpService.toPostData(params || {});
        const allHeaders = {
            ...(headers || {}),
            'content-type': 'application/x-www-form-urlencoded'
        };
        return HttpService.postData(url, paramsString, allHeaders);
    }

    static createPostRequest(url, headers = {}, callback) {
        const urlInfo = URL.parse(url);
        const isHttps = urlInfo.protocol === 'https:';
        const client = isHttps ? https : http;
        const options = {
            host: urlInfo.hostname,
            port: urlInfo.port,
            path: urlInfo.path,
            method: 'POST',
            headers: { ...(headers || {}) }
        };
        return client.request(options, callback);
    }

    static postData(url, data = null, headers = {}) {
        return new Promise((resolve, reject) => {
            const req = HttpService.createPostRequest(url, headers, (resp) => {
                const chunks = [];
                resp.on('data', (chunk) => chunks.push(chunk));
                resp.on('end', () => resolve(Buffer.concat(chunks)));
                resp.on('error', (err) => {
                    log.info("http response error: " + err.message);
                    reject(err);
                });
            }).on("error", (err) => {
                reject(err);
                log.info("http request error: " + err.message);
            });

            if (data !== null && data !== undefined) {
                req.write(data);
            }
            req.end();
        });
    }

    static postStreamData(url, stream = null, headers = {}) {
        return new Promise((resolve, reject) => {
            const req = HttpService.createPostRequest(url, headers, (resp) => {
                const chunks = [];
                resp.on('data', (chunk) => chunks.push(chunk));
                resp.on('end', () => resolve(Buffer.concat(chunks)));
                resp.on('error', (err) => {
                    log.info("http response error: " + err.message);
                    reject(err);
                });
            }).on("error", (err) => {
                reject(err);
                log.info("http request error: " + err.message);
            });

            stream.pipe(req);
        });
    }

    static toPostData(params) {
        return Object.keys(params).map((k) => encodeURIComponent(k) + "=" + encodeURIComponent(params[k])).join('&');
    }
}

module.exports = HttpService;
