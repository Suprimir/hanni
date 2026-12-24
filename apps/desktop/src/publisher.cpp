// Offscreen EPUB layout service. One memory-only origin per process. The
// desktop feeds verified EPUB entries over stdin, never a filesystem URL.
#include <QApplication>
#include <QBuffer>
#include <QElapsedTimer>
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
#define HANNI_LAYOUT
#include "helper_io.h"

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
#ifdef _WIN32
        // Qt picks Arial for every one of these when it runs without a visible window.
        settings()->setFontFamily(S::StandardFont, "Georgia");
        settings()->setFontFamily(S::SerifFont, "Georgia");
        settings()->setFontFamily(S::FixedFont, "Consolas");
#endif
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
// Use the same descriptor API for both frames and live commands. Even
// unbuffered fread can consume the next command's first byte on Windows.
static bool readBytes(void *out, unsigned count) {
#ifdef _WIN32
    auto data = static_cast<char *>(out);
    while (count) {
        const int n = _read(_fileno(stdin), data, count);
        if (n <= 0)
            return false;
        count -= n;
        data += n;
    }
    return true;
#else
    return !count || fread(out, 1, count, stdin) == count;
#endif
}
static bool frame(QByteArray &bytes, quint32 limit) {
    quint32 len;
    if (!readBytes(&len, sizeof len))
        return false;
    len = qFromBigEndian(len);
    if (len > limit)
        return false;
    bytes.resize(len);
    return readBytes(bytes.data(), len);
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
    // One open document. Continuous reading keeps the neighbors of the one on screen, because
    // both show at once where they meet.
    struct Sheet {
        QString path;
        QWebEngineView *view;
        bool ready = false, broken = false;
        bool loaded = true;
        // The style of this document hides or tints the mark: wait a fixed time instead.
        bool unmarked = false;
        QElapsedTimer age = {};
    };
    QWebEngineProfile *profile;
    const Archive &archive;
    QList<Sheet *> sheets; // The last one is the most recently used.
    Sheet *sheet = nullptr;
    bool waiting = false;
#ifdef _WIN32
    // Win32 anonymous pipes aren't sockets. Check readiness on the Qt
    // event loop so a pending reader command cannot block painting.
    QTimer input;
    void listen(bool on) { if (on) input.start(12); else input.stop(); }
#else
    QSocketNotifier input{STDIN_FILENO, QSocketNotifier::Read};
    void listen(bool on) { input.setEnabled(on); }
#endif
    QJsonObject command;
    QByteArray pending;
    QString script;
    quint32 stamp = 0;
    QTimer watchdog;

    void fail() { QCoreApplication::exit(4); }
    Sheet *open(const QString &path, QSize size) {
        for (auto *s : sheets)
            if (s->path == path) {
                sheets.removeOne(s);
                sheets.append(s);
                return s;
            }
        auto *s = new Sheet{path, new QWebEngineView};
        s->view->setPage(new Page(profile, archive, s->view));
        s->view->resize(size);
        s->view->show();
        connect(s->view, &QWebEngineView::loadFinished, this, [this, s](bool ok) {
            if (s->ready || s->broken)
                return;
            if (!ok) {
                s->broken = true;
                if (waiting && sheet == s)
                    answer();
                return;
            }
            QTimer::singleShot(50, s->view, [this, s] {
                s->ready = true;
                s->age.start();
                if (waiting && sheet == s)
                    answer();
            });
        });
        sheets.append(s);
        s->view->setUrl(resource(path));
        return s;
    }
    void answer() {
        waiting = false;
        if (!sheet->broken)
            paint();
        else if (!command.value("measure").toString().isEmpty())
            reply(QJsonObject{{"broken", true}});
        else
            fail();
    }
    // A reply without a picture.
    void reply(const QJsonObject &report) {
        const auto bytes = QJsonDocument(report).toJson(QJsonDocument::Compact);
        const auto size = qToBigEndian(quint32(bytes.size()));
        if (fwrite(&size, 4, 1, stdout) != 1 ||
            fwrite(bytes.constData(), bytes.size(), 1, stdout) != 1 || fflush(stdout)) {
            fail();
            return;
        }
        watchdog.stop();
        listen(true);
    }
    void paint(int retries = 240) {
        auto &view = *sheet->view;
        command["settled"] = !retries;
        // Neighboring requests get clearly different colors.
        stamp = (stamp + 0x35a7c3) & 0xffffff;
        command["stamp"] = sheet->unmarked ? QString() : QColor::fromRgb(stamp).name();
        auto json = QJsonDocument(command).toJson(QJsonDocument::Compact);
        view.page()->runJavaScript(
            script + "(" + QString::fromUtf8(json) + ")", QWebEngineScript::ApplicationWorld,
            [this, retries](const QVariant &answer) {
                const auto report = QJsonDocument::fromVariant(answer);
                if (!report.isObject()) {
                    if (!command.value("measure").toString().isEmpty())
                        reply(QJsonObject{{"broken", true}});
                    else
                        fail();
                    return;
                }
                if (report.object().contains("resizing")) {
                    QTimer::singleShot(4, this, [this, retries] { paint(retries - 1); });
                    return;
                }
                if (command["op"] == "preview") {
                    reply(report.object());
                    return;
                }
                auto bytes = report.toJson(QJsonDocument::Compact);
                const auto size = qToBigEndian(quint32(bytes.size()));
                if (fwrite(&size, 4, 1, stdout) != 1 ||
                    fwrite(bytes.constData(), bytes.size(), 1, stdout) != 1) {
                    fail();
                    return;
                }
                // Let the compositor present the updated layout before capture.
                const auto expected = report.object().value("proofX");
                // A document just opened may still be bringing its fonts and pictures.
                const int wait = sheet->unmarked ? 125
                                 : sheet->loaded ? int(std::max<qint64>(4, 125 - sheet->age.elapsed()))
                                                 : 4;
                QTimer::singleShot(wait, this, [this, expected] {
                    capture(expected, 125);
                });
            });
    }
    void capture(QJsonValue expected, int retries) {
        auto &view = *sheet->view;
        // A JS scroll can finish before Chromium has committed that viewport.
        // Never return pixels from the preceding page under the new page number.
        if (expected.isDouble() &&
            qAbs(view.page()->scrollPosition().x() - expected.toDouble()) > 0.5) {
            if (!retries) {
                fail();
                return;
            }
            QTimer::singleShot(4, this, [this, expected, retries] {
                capture(expected, retries - 1);
            });
            return;
        }
        auto image = view.grab().toImage().convertToFormat(QImage::Format_RGBA8888);
        // Wait for the picture itself instead of guessing how long it takes.
        const bool shown = !image.isNull() && (image.pixel(0, 0) & 0xffffff) == stamp;
        if (!shown && retries && !sheet->unmarked) {
            QTimer::singleShot(4, this, [this, expected, retries] {
                capture(expected, retries - 1);
            });
            return;
        }
        if (sheet->loaded)
            sheet->unmarked = !shown;
        sheet->loaded = false;
        for (int y = 0; y < 2; y++)
            for (int x = 0; x < 2; x++)
                image.setPixel(x, y, image.pixel(2, y));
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
        listen(true);
        // The documents that come next, so reaching them does not have to wait.
        for (const auto &path : command["near"].toArray())
            if (archive.files.contains(path.toString()))
                open(path.toString(), view.size());
    }
    void receive() {
        char buf[8192];
#ifdef _WIN32
        DWORD available = 0;
        if (!PeekNamedPipe(GetStdHandle(STD_INPUT_HANDLE), nullptr, 0, nullptr, &available, nullptr)) {
            QCoreApplication::quit();
            return;
        }
        if (!available)
            return;
        const auto n = _read(_fileno(stdin), buf, std::min<DWORD>(available, sizeof buf));
#else
        const auto n = read(STDIN_FILENO, buf, sizeof buf);
#endif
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
        listen(false);
        watchdog.start(15000);
        command = QJsonDocument::fromJson(pending).object();
        pending.clear();
        const int width = command["w"].toInt(), height = command["h"].toInt();
        if (width < 120 || height < 100 || width > 4096 || height > 4096) {
            fail();
            return;
        }
        sheet = open(command["path"].toString(), QSize(width, height));
        sheet->view->resize(width, height);
        // Those on screen and one at each side.
        const auto limit = command["flow"].toBool() ? command["shown"].toInt(1) + 2 : 1;
        while (sheets.size() > limit) {
            auto *old = sheets.takeFirst();
            delete old->view;
            delete old;
        }
        waiting = true;
        if (sheet->ready || sheet->broken)
            answer();
    }

  public:
    Renderer(QWebEngineProfile *profile, const Archive &archive, QString source)
        : profile(profile), archive(archive), script(std::move(source)) {
        connect(&watchdog, &QTimer::timeout, this, [this] { fail(); });
#ifdef _WIN32
        connect(&input, &QTimer::timeout, this, [this] { receive(); });
        listen(true);
#else
        connect(&input, &QSocketNotifier::activated, this, [this] { receive(); });
#endif
    }
    ~Renderer() override {
        for (auto *s : sheets) {
            delete s->view;
            delete s;
        }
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
#ifdef _WIN32
    if (!binaryPipes())
        return 2;
#endif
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