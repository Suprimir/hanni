// Compile against Qt6WebEngineWidgets; run with QT_QPA_PLATFORM=offscreen.
#define HANNI_STYLE_TEST
#include "../src/publisher.cpp"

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
    QWebEngineView window;
    auto page = new Page(&profile, archive, &window);
    window.setPage(page);
    window.show();
    window.setUrl(resource(header["sections"].toArray().at(0).toArray().at(0).toString()));
    QTimer::singleShot(15000, &app, [] { QCoreApplication::exit(3); });
    QObject::connect(page, &QWebEnginePage::loadFinished, &app, [page](bool ok) {
        if (!ok) {
            QCoreApplication::exit(4);
            return;
        }
        QTimer::singleShot(500, page, [page] {
            page->runJavaScript(
                R"JS(
                (() => {
                    const p=document.querySelector('p'), s=getComputedStyle(p);
                    return [s.color,s.textIndent,s.fontStyle,s.fontWeight,
                        getComputedStyle(p,'::before').content,
                        document.querySelector('img').naturalWidth,
                        document.fonts.size,[...document.fonts][0]?.status,
                        document.title,document.querySelectorAll('img')[1].naturalWidth,
                        getComputedStyle(document.querySelector('section')).display,
                        document.querySelectorAll('img')[2].naturalWidth];
                })()
            )JS",
                QWebEngineScript::ApplicationWorld, [](const QVariant &v) {
                    const auto result = QJsonArray::fromVariantList(v.toList());
                    fprintf(stderr, "%s\n",
                            QJsonDocument(result).toJson(QJsonDocument::Compact).constData());
                    QCoreApplication::exit(result == QJsonArray{"rgb(17, 34, 51)", "23px", "italic",
                                                                "700", "\"A\"", 19, 1, "loaded",
                                                                "Original", 0, "grid", 0}
                                               ? 0
                                               : 5);
                });
        });
    });
    return app.exec();
}