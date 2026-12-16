// Linux publisher layout window. One memory-only origin per process. The
// desktop feeds verified EPUB entries over stdin, never a filesystem URL.
#include <QApplication>
#include <QBuffer>
#include <QComboBox>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QLabel>
#include <QMainWindow>
#include <QMimeDatabase>
#include <QPushButton>
#include <QShortcut>
#include <QSocketNotifier>
#include <QTimer>
#include <QVBoxLayout>
#include <QWebEngineDownloadRequest>
#include <QWebEngineHistory>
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

class ReaderWindow final : public QMainWindow {
    QWebEngineView *view = new QWebEngineView;
    QComboBox *contents = new QComboBox;
    QPushButton *previous = new QPushButton("‹  Previous");
    QPushButton *next = new QPushButton("Next  ›");
    QLabel *zoomLabel = new QLabel;
    QLabel *status = new QLabel;
    QTimer debounce;
    QList<QUrl> sections;
    int current = 0;
    int zoom = 100;
    bool ready = false;
    int resumeY = 0, resumeX = 0;
    void save() {
        if (!ready ||
            !view->url().matches(sections[current], QUrl::RemoveFragment | QUrl::RemoveQuery))
            return;
        auto pos = view->page()->scrollPosition();
        printf("%d %d %d %d\n", current, qRound(pos.x()), qRound(pos.y()), zoom);
        fflush(stdout);
    }
    void updateNav() {
        contents->setCurrentIndex(current);
        previous->setEnabled(current > 0);
        next->setEnabled(current + 1 < sections.size());
        zoomLabel->setText(QString::number(zoom) + "%");
        status->setText(QString("%1 / %2").arg(current + 1).arg(sections.size()));
    }
    void visit(int index) {
        if (index < 0 || index >= sections.size())
            return;
        current = index;
        updateNav();
        const auto url = sections[current];
        const bool same = view->url().matches(url, QUrl::RemoveFragment);
        if (!same)
            ready = false;
        view->setUrl(url);
        if (same)
            debounce.start();
    }
    void scale(int value) {
        zoom = std::clamp(value, 50, 300);
        view->setZoomFactor(zoom / 100.);
        updateNav();
        debounce.start();
    }

  public:
    ReaderWindow(QWebEngineProfile *profile, const Archive &archive, const QJsonObject &header) {
        setWindowTitle(header["title"].toString() + " — Hanni · Publisher layout");
        resize(1000, 810);
        auto *root = new QWidget;
        auto *layout = new QVBoxLayout(root);
        layout->setSpacing(0);
        layout->setContentsMargins(0, 0, 0, 0);
        auto *bar = new QWidget;
        auto *tools = new QHBoxLayout(bar);
        tools->setContentsMargins(14, 9, 14, 9);
        auto *back = new QPushButton("‹  Hanni");
        auto *history = new QPushButton("Back");
        auto *smaller = new QPushButton("−");
        auto *larger = new QPushButton("+");
        smaller->setAccessibleName("Zoom out");
        larger->setAccessibleName("Zoom in");
        contents->setAccessibleName("Contents");
        contents->setSizeAdjustPolicy(QComboBox::AdjustToMinimumContentsLengthWithIcon);
        contents->setMinimumContentsLength(5);
        bar->setStyleSheet(
            "QWidget{background:#f8f5ed;color:#292c27;font-size:14px;}"
            "QPushButton,QComboBox{padding:6px 9px;border:1px solid transparent;border-radius:5px;}"
            "QComboBox{background:#fffefa;border-color:#dfddd4;}"
            "QPushButton:hover,QComboBox:hover{background:#e1eee8;}"
            "QPushButton:focus,QComboBox:focus{border-color:#ab4117;}"
            "QPushButton:disabled{color:#817d76;}");
        tools->addWidget(back);
        tools->addWidget(history);
        tools->addWidget(contents, 1);
        tools->addWidget(smaller);
        tools->addWidget(zoomLabel);
        tools->addWidget(larger);
        auto *foot = new QWidget;
        foot->setStyleSheet(bar->styleSheet());
        auto *bottom = new QHBoxLayout(foot);
        bottom->setContentsMargins(14, 6, 14, 6);
        bottom->addWidget(previous);
        bottom->addStretch();
        bottom->addWidget(status);
        bottom->addStretch();
        bottom->addWidget(next);
        layout->addWidget(bar);
        layout->addWidget(view, 1);
        layout->addWidget(foot);
        setCentralWidget(root);
        auto *page = new Page(profile, archive, view);
        view->setPage(page);
        view->setContextMenuPolicy(Qt::NoContextMenu);
        for (auto item : header["sections"].toArray()) {
            const auto entry = item.toArray();
            sections.append(resource(entry.at(0).toString(), entry.at(1).toString()));
            contents->addItem(entry.at(2).toString());
        }
        debounce.setInterval(200);
        debounce.setSingleShot(true);
        connect(&debounce, &QTimer::timeout, this, [this] { save(); });
        connect(page, &QWebEnginePage::scrollPositionChanged, this, [this] {
            if (ready)
                debounce.start();
        });
        connect(view, &QWebEngineView::loadStarted, this, [this] { ready = false; });
        connect(view, &QWebEngineView::urlChanged, this, [this](const QUrl &url) {
            int index = sections.indexOf(url);
            if (index < 0 && !url.matches(sections[current], QUrl::RemoveFragment)) {
                for (int i = 0; i < sections.size(); i++) {
                    if (sections[i].matches(url, QUrl::RemoveFragment)) {
                        index = i;
                        break;
                    }
                }
            }
            if (index >= 0)
                current = index;
            updateNav();
            if (ready)
                debounce.start();
        });
        connect(view, &QWebEngineView::loadFinished, this, [this, page](bool ok) {
            ready = ok;
            if (!ok) {
                status->setText("Could not load this section");
                return;
            }
            if (resumeY || resumeX) {
                // Qt reports zoomed viewport coordinates; scrollTo uses CSS pixels.
                page->runJavaScript(QString("window.scrollTo(%1,%2)")
                                        .arg(resumeX / page->zoomFactor())
                                        .arg(resumeY / page->zoomFactor()),
                                    QWebEngineScript::ApplicationWorld);
                resumeY = resumeX = 0;
            }
            updateNav();
            debounce.start();
            view->setFocus();
        });
        connect(contents, &QComboBox::activated, this, [this](int i) { visit(i); });
        connect(previous, &QPushButton::clicked, this, [this] { visit(current - 1); });
        connect(next, &QPushButton::clicked, this, [this] { visit(current + 1); });
        connect(back, &QPushButton::clicked, this, &QWidget::close);
        history->setEnabled(false);
        connect(page, &QWebEnginePage::urlChanged, history,
                [page, history] { history->setEnabled(page->history()->canGoBack()); });
        connect(history, &QPushButton::clicked, view, &QWebEngineView::back);
        connect(smaller, &QPushButton::clicked, this, [this] { scale(zoom - 10); });
        connect(larger, &QPushButton::clicked, this, [this] { scale(zoom + 10); });
        new QShortcut(QKeySequence("Esc"), this, [this] { close(); });
        new QShortcut(QKeySequence("Ctrl+T"), this, [this] { contents->showPopup(); });
        new QShortcut(QKeySequence("Ctrl+]"), this, [this] { visit(current + 1); });
        new QShortcut(QKeySequence("Ctrl+["), this, [this] { visit(current - 1); });
        new QShortcut(QKeySequence("Ctrl+="), this, [this] { scale(zoom + 10); });
        new QShortcut(QKeySequence("Ctrl++"), this, [this] { scale(zoom + 10); });
        new QShortcut(QKeySequence("Ctrl+-"), this, [this] { scale(zoom - 10); });
        new QShortcut(QKeySequence("Ctrl+0"), this, [this] { scale(100); });
        connect(qApp, &QApplication::aboutToQuit, this, [this] { save(); });
        const auto saved = header.value("position").toArray();
        resumeX = saved.at(1).toInt();
        resumeY = saved.at(2).toInt();
        scale(saved.at(3).toInt(100));
        visit(std::clamp(saved.at(0).toInt(), 0, int(sections.size() - 1)));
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
    registerOrigin();
    QApplication app(argc, argv);
    Offline offline;
    Archive archive;
    QJsonObject header;
    if (!readBook(archive, header))
        return 2;
    QWebEngineProfile profile;
    configure(profile, offline, archive);
    ReaderWindow window(&profile, archive, header);
    QSocketNotifier parent(STDIN_FILENO, QSocketNotifier::Read);
    QObject::connect(&parent, &QSocketNotifier::activated, &app, [] { QApplication::quit(); });
    window.show();
    return app.exec();
}
#endif