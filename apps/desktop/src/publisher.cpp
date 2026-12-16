// Offscreen EPUB layout service. One memory-only origin per process. The
// desktop feeds verified EPUB entries over stdin, never a filesystem URL.
#include <QApplication>
#include <QBuffer>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QMimeDatabase>
#include <QSocketNotifier>
#include <QTimer>
#include <QWebEngineDownloadRequest>
#include <QWebEnginePage>
#include <QWebEngineProfile>
#include <QWebEngineScript>
#include <QWebEngineSettings>
#include <QWebEngineUrlRequestInterceptor>
#include <QWebEngineUrlRequestJob>
#include <QWebEngineUrlScheme>
#include <QWebEngineUrlSchemeHandler>
#include <QWebEngineView>
#include <QXmlStreamReader>
#include <QtEndian>
#include <algorithm>
#include <cstdio>
#include <unistd.h>

static bool local(const QUrl &url) {
    return url.scheme() == "hanni" && url.host() == "book" && url.userInfo().isEmpty() &&
           url.port() == -1;
}
static QString pathOf(const QUrl &url) { return url.path(QUrl::FullyDecoded).mid(1); }
static QUrl resource(const QString &path, const QString &fragment = {}) {
    QUrl url("hanni://book/");
    url.setPath("/" + path, QUrl::DecodedMode);
    url.setFragment(fragment, QUrl::DecodedMode);
    return url;
}

class Offline final : public QWebEngineUrlRequestInterceptor {
  public:
    void interceptRequest(QWebEngineUrlRequestInfo &info) override {
        const auto url = info.requestUrl();
        if (!local(url) && url.scheme() != "data")
            info.block(true);
    }
};

static QByteArray mime(const QString &path, const QByteArray &bytes) {
    const QString ext = path.section('.', -1).toLower();
    if (ext == "xhtml" || ext == "html" || ext == "htm" || ext == "xht") {
        // Preserve XHTML namespaces, SVG and self-closing elements. EPUB 2
        // files using undeclared HTML entities need the tolerant HTML parser.
        QXmlStreamReader xml(bytes);
        if (xml.readNextStartElement() &&
            xml.namespaceUri() == QStringLiteral("http://www.w3.org/1999/xhtml")) {
            while (!xml.atEnd())
                xml.readNext();
            if (!xml.hasError())
                return "application/xhtml+xml";
        }
        return "text/html";
    }
    if (ext == "css")
        return "text/css";
    if (ext == "woff" || ext == "woff2" || ext == "ttf" || ext == "otf")
        return "font/" + ext.toLatin1();
    if (ext == "svg")
        return "image/svg+xml";
    return QMimeDatabase().mimeTypeForFile(path, QMimeDatabase::MatchExtension).name().toLatin1();
}

class Archive final : public QWebEngineUrlSchemeHandler {
  public:
    QHash<QString, QByteArray> files;
    void requestStarted(QWebEngineUrlRequestJob *job) override {
        const auto url = job->requestUrl();
        const auto path = pathOf(url);
        if (!local(url) || job->requestMethod() != "GET" || !files.contains(path)) {
            job->fail(QWebEngineUrlRequestJob::UrlNotFound);
            return;
        }
        auto *buffer = new QBuffer(job);
        buffer->setData(files.value(path));
        buffer->open(QIODevice::ReadOnly);
        job->setAdditionalResponseHeaders(
            {{"Content-Security-Policy",
              "default-src 'none'; style-src 'self' 'unsafe-inline' data:; img-src 'self' data:; "
              "font-src 'self' data:; script-src 'none'; frame-src 'none'; object-src 'none'; "
              "base-uri 'self'; form-action 'none'"}});
        job->reply(mime(path, buffer->data()), buffer);
    }
};

class Page final : public QWebEnginePage {
  public:
    Page(QWebEngineProfile *profile, const Archive &archive, QObject *parent)
        : QWebEnginePage(profile, parent), archive(archive) {
        using S = QWebEngineSettings;
        for (auto option :
             {S::JavascriptEnabled, S::JavascriptCanOpenWindows, S::LocalStorageEnabled,
              S::LocalContentCanAccessRemoteUrls, S::LocalContentCanAccessFileUrls,
              S::DnsPrefetchEnabled, S::HyperlinkAuditingEnabled, S::PluginsEnabled,
              S::PdfViewerEnabled, S::NavigateOnDropEnabled, S::WebGLEnabled,
              S::AllowRunningInsecureContent, S::ErrorPageEnabled}) {
            settings()->setAttribute(option, false);
        }
        settings()->setDefaultTextEncoding("UTF-8");
        settings()->setUnknownUrlSchemePolicy(S::DisallowUnknownUrlSchemes);
        setAudioMuted(true);
    }
    bool acceptNavigationRequest(const QUrl &url, NavigationType type, bool main) override {
        return main && local(url) && archive.files.contains(pathOf(url)) &&
               type != NavigationTypeFormSubmitted && type != NavigationTypeRedirect;
    }
    QWebEnginePage *createWindow(WebWindowType) override { return nullptr; }

  private:
    const Archive &archive;
};

// Length-prefixed frames avoid temporary extraction, localhost servers
// and passing book data or paths through command-line arguments.
static bool frame(QByteArray &bytes, quint32 limit) {
    quint32 len;
    if (fread(&len, sizeof len, 1, stdin) != 1)
        return false;
    len = qFromBigEndian(len);
    if (len > limit)
        return false;
    bytes.resize(len);
    return !len || fread(bytes.data(), 1, len, stdin) == len;
}
static bool readBook(Archive &archive, QJsonObject &header) {
    QByteArray data;
    if (!frame(data, 16 * 1024 * 1024))
        return false;
    header = QJsonDocument::fromJson(data).object();
    const auto count = header.value("count").toInt();
    if (count < 1 || count > 10000 || header.value("sections").toArray().isEmpty())
        return false;
    qint64 left = 256 * 1024 * 1024;
    for (int i = 0; i < count; i++) {
        QByteArray name, bytes;
        if (!frame(name, 65535) || !frame(bytes, 64 * 1024 * 1024))
            return false;
        left -= bytes.size();
        if (left < 0)
            return false;
        archive.files.insert(QString::fromUtf8(name), bytes);
    }
    return true;
}

// The only visible window belongs to Rune. Render one bounded viewport per
// request; never allocate a bitmap as tall as the entire chapter.
class Renderer : public QObject {
    QWebEngineView view;
    QSocketNotifier input{STDIN_FILENO, QSocketNotifier::Read};
    QJsonObject command;
    QByteArray pending;
    QString script;
    bool loading = false;
    bool fresh = true;
    QTimer watchdog;

    void fail() { QCoreApplication::exit(4); }
    void paint() {
        auto json = QJsonDocument(command).toJson(QJsonDocument::Compact);
        view.page()->runJavaScript(
            script + "(" + QString::fromUtf8(json) + ")", QWebEngineScript::ApplicationWorld,
            [this](const QVariant &answer) {
                const auto report = QJsonDocument::fromVariant(answer);
                if (!report.isObject()) {
                    fail();
                    return;
                }
                auto bytes = report.toJson(QJsonDocument::Compact);
                const auto size = qToBigEndian(quint32(bytes.size()));
                if (fwrite(&size, 4, 1, stdout) != 1 ||
                    fwrite(bytes.constData(), bytes.size(), 1, stdout) != 1) {
                    fail();
                    return;
                }
                if (command["op"] == "preview") {
                    if (fflush(stdout)) {
                        fail();
                        return;
                    }
                    watchdog.stop();
                    input.setEnabled(true);
                    return;
                }
                // Let the compositor present the updated layout before capture.
                QTimer::singleShot(fresh ? 125 : 35, this, [this] {
                    fresh = false;
                    const auto image =
                        view.grab().toImage().convertToFormat(QImage::Format_RGBA8888);
                    if (image.isNull() || image.size() != view.size()) {
                        fail();
                        return;
                    }
                    if (fwrite(image.constBits(), image.sizeInBytes(), 1, stdout) != 1 ||
                        fflush(stdout)) {
                        fail();
                        return;
                    }
                    watchdog.stop();
                    input.setEnabled(true);
                });
            });
    }
    void receive() {
        char buf[8192];
        const auto n = read(STDIN_FILENO, buf, sizeof buf);
        if (n <= 0) {
            QCoreApplication::quit();
            return;
        }
        pending.append(buf, n);
        if (pending.size() > 16 * 1024 * 1024) {
            fail();
            return;
        }
        if (!pending.endsWith('\n'))
            return;
        input.setEnabled(false);
        watchdog.start(15000);
        command = QJsonDocument::fromJson(pending).object();
        pending.clear();
        const int width = command["w"].toInt(), height = command["h"].toInt();
        if (width < 120 || height < 100 || width > 4096 || height > 4096) {
            fail();
            return;
        }
        fresh = view.size() != QSize(width, height);
        view.resize(width, height);
        const auto url = resource(command["path"].toString());
        if (!view.url().matches(url, QUrl::RemoveFragment)) {
            fresh = true;
            loading = true;
            view.setUrl(url);
        } else
            paint();
    }

  public:
    Renderer(QWebEngineProfile *profile, const Archive &archive, QString source)
        : script(std::move(source)) {
        connect(&watchdog, &QTimer::timeout, this, [this] { fail(); });
        view.setPage(new Page(profile, archive, &view));
        view.show();
        connect(&input, &QSocketNotifier::activated, this, [this] { receive(); });
        connect(&view, &QWebEngineView::loadFinished, this, [this](bool ok) {
            if (!loading)
                return;
            loading = false;
            if (!ok) {
                fail();
                return;
            }
            QTimer::singleShot(50, this, [this] { paint(); });
        });
    }
};
static void registerOrigin() {
    QWebEngineUrlScheme scheme("hanni");
    scheme.setSyntax(QWebEngineUrlScheme::Syntax::Host);
    scheme.setFlags(QWebEngineUrlScheme::SecureScheme | QWebEngineUrlScheme::CorsEnabled);
    QWebEngineUrlScheme::registerScheme(scheme);
}
static void configure(QWebEngineProfile &profile, Offline &offline, Archive &archive) {
    profile.setHttpCacheType(QWebEngineProfile::NoCache);
    profile.setUrlRequestInterceptor(&offline);
    profile.installUrlSchemeHandler("hanni", &archive);
    QObject::connect(&profile, &QWebEngineProfile::downloadRequested, &profile,
                     [](QWebEngineDownloadRequest *r) { r->cancel(); });
}
#ifndef HANNI_STYLE_TEST
int main(int argc, char **argv) {
    setvbuf(stdin, nullptr, _IONBF, 0);
    registerOrigin();
    QApplication app(argc, argv);
    Offline offline;
    Archive archive;
    QJsonObject header;
    if (!readBook(archive, header))
        return 2;
    QWebEngineProfile profile;
    configure(profile, offline, archive);
    QByteArray script;
    if (!frame(script, 128 * 1024))
        return 2;
    Renderer renderer(&profile, archive, QString::fromUtf8(script));
    return app.exec();
}
#endif