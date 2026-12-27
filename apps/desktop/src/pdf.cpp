// Offline fixed-layout service. Only the verified bytes and viewport commands
// cross the pipes. Never execute document actions or follow links.
#include <QCache>
#include <QCoreApplication>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QPainter>
#include <QtEndian>
#include <cmath>
#include <iostream>
#include <poppler-qt6.h>
#include "helper_io.h"

using namespace Poppler;
using Array = QJsonArray;
using Object = QJsonObject;
// Page bookmarks encode the vertical fraction in millionths, well outside
// the UTF-16 offset range used by text highlights and search results.
static constexpr int Position = 1000000000;
static bool send(const Object &obj, const QImage &image = {}) {
  auto data = QJsonDocument(obj).toJson(QJsonDocument::Compact);
  auto len = qToBigEndian(quint32(data.size()));
  if (fwrite(&len, 4, 1, stdout) != 1 ||
      fwrite(data.data(), data.size(), 1, stdout) != 1)
    return false;
  if (!image.isNull() &&
      fwrite(image.constBits(), image.sizeInBytes(), 1, stdout) != 1)
    return false;
  return !fflush(stdout);
}
struct Word {
  int start, end;
  QRectF rect;
};
struct Words {
  QString text;
  QList<Word> words;
  explicit Words(Page &page) {
    for (const auto &box : page.textList()) {
      auto word = box->text().simplified();
      if (word.isEmpty())
        continue;
      if (!text.isEmpty())
        text += ' ';
      int start = text.size();
      text += word;
      words.append({start, int(text.size()), box->boundingBox()});
      if (text.size() > 200000)
        break;
    }
  }
};
// One box per line for the words in [lo, hi). Bridge normal inter-word spaces
// but never join columns or lines. An empty clip keeps the whole words.
static QList<QRectF> lines(const QList<Word> &words, int lo, int hi,
                           const QRectF &clip) {
  QList<QRectF> boxes;
  QRectF line;
  for (const auto &word : words) {
    if (word.end <= lo || word.start >= hi)
      continue;
    auto r = clip.isEmpty() ? word.rect : word.rect.intersected(clip);
    if (r.isEmpty())
      continue;
    auto gap = std::max(r.left() - line.right(), line.left() - r.right());
    if (!line.isEmpty() && gap < r.height() * .6 &&
        std::abs(line.center().y() - r.center().y()) < r.height() * .3)
      line = line.united(r);
    else {
      if (!line.isEmpty())
        boxes.append(line);
      line = r;
    }
  }
  if (!line.isEmpty())
    boxes.append(line);
  return boxes;
}
static QSizeF dimensions(Page &p) {
  auto size = p.pageSizeF();
  if (!(size.width() >= 1 && size.height() >= 1 && size.width() <= 100000 &&
        size.height() <= 100000))
    exit(3);
  return size;
}
static QImage thumbnail(Page &page, int w, int h) {
  auto s = dimensions(page);
  double dpi = 72 * std::min(w / s.width(), h / s.height());
  return page.renderToImage(dpi, dpi).convertToFormat(QImage::Format_RGBA8888);
}
struct View {
  // Cache only two modest rasters. Oversized pages use clipped rendering.
  struct Cached {
    Words words;
    QImage image;
    double zoom = 0;
    explicit Cached(Page &page) : words(page) {}
  };
  QCache<int, Cached> cache{2};
  Document &doc;
  int index = -1;
  double offset = 0;
  int pan = 0;
  struct Layer {
    int page;
    QRectF bounds;
    QString text;
    QList<Word> words;
    // Every word of the page in points, for highlight places that do not
    // depend on the viewport.
    QList<Word> all;
    QSizeF size;
  };
  QList<Layer> layers;
  QImage frame;
  Object report;
  bool pick(const Array &points, bool preview) {
    Array boxes, selection, area;
    int page = index;
    if (points.size() == 4) {
      QPointF a(points[0].toDouble(), points[1].toDouble()),
          b(points[2].toDouble(), points[3].toDouble());
      for (const auto &l : layers) {
        if (!l.bounds.contains(a) || l.words.empty())
          continue;
        auto nearest = [&](QPointF pt) {
          double best = 1e30;
          Word result{};
          for (auto &word : l.words) {
            auto r = word.rect;
            double dx = std::max({0., r.left() - pt.x(), pt.x() - r.right()});
            double dy = std::max({0., r.top() - pt.y(), pt.y() - r.bottom()});
            double distance = dx * dx + dy * dy * 9;
            if (distance < best) {
              best = distance;
              result = word;
            }
          }
          return result;
        };
        auto first = nearest(a), last = nearest(b);
        if (a == b && !first.rect.adjusted(-3, -3, 3, 3).contains(a))
          break;
        int lo = std::min(first.start, last.start),
            hi = std::max(first.end, last.end);
        if (hi - lo > 4096)
          break;
        selection = {lo, hi, l.text.mid(lo, hi - lo)};
        page = l.page;
        boxes = rects(l, lo, hi);
        // Page fractions keep the place of the highlight if another text
        // engine counts the characters differently.
        for (const auto &r : lines(l.all, lo, hi, {}))
          area.append(Array{r.x() / l.size.width(), r.y() / l.size.height(),
                            r.width() / l.size.width(),
                            r.height() / l.size.height()});
        break;
      }
    }
    if (preview)
      return send({{"boxes", boxes}, {"selection", selection}});
    Object info = report;
    if (!selection.empty()) {
      info["selection"] = selection;
      info["area"] = area;
    }
    info["pickPage"] = page;
    info["boxes"] = boxes;
    return send(info, frame);
  }
  Array rects(const Layer &l, int lo, int hi) {
    Array boxes;
    for (const auto &r : lines(l.words, lo, hi, QRectF(frame.rect())))
      boxes.append(Array{r.x(), r.y(), r.width(), r.height()});
    return boxes;
  }
  // Frame boxes for a highlight saved as page fractions.
  Array fromArea(const Layer &l, const Array &area) {
    Array boxes;
    for (auto value : area) {
      auto f = value.toArray();
      if (f.size() != 4 || boxes.size() >= 256)
        continue;
      double v[4];
      bool ok = true;
      for (int k = 0; k < 4; k++) {
        v[k] = f[k].toDouble(NAN);
        ok = ok && std::isfinite(v[k]) && std::abs(v[k]) <= 4;
      }
      if (!ok)
        continue;
      auto &b = l.bounds;
      auto r = QRectF(b.x() + v[0] * b.width(), b.y() + v[1] * b.height(),
                      v[2] * b.width(), v[3] * b.height())
                   .intersected(QRectF(frame.rect()));
      if (!r.isEmpty())
        boxes.append(Array{r.x(), r.y(), r.width(), r.height()});
    }
    return boxes;
  }
  bool paint(const Object &q) {
    auto op = q["op"].toString();
    if (op == "preview" || op == "select")
      return pick(q["pick"].toArray(), op == "preview");
    int w = q["w"].toInt(), h = q["h"].toInt();
    if (w < 120 || h < 100 || w > 4096 || h > 4096)
      return false;
    auto style = q["style"].toArray();
    bool fit = style[1].toInt() == 1;
    double zoom = style[2].toInt() / 100.;
    if (zoom < 0.1 || zoom > 3)
      return false;
    int next = q["section"].toInt(), anchor = q["anchor"].toInt(),
        delta = q["delta"].toInt();
    if (next < 0 || next >= doc.numPages())
      return false;
    if (next != index || op == "start" || op == "last") {
      offset = 0;
      pan = 0;
    }
    index = next;
    auto scale = [&](QSizeF s) {
      double width = (w - 20.) / s.width();
      return fit ? std::min(width, (h - 16.) / s.height()) : width * zoom;
    };
    auto height = [&](int i) {
      auto p = doc.page(i);
      if (!p)
        exit(3);
      auto s = dimensions(*p);
      return std::max(1., s.height() * scale(s)) + 12.;
    };
    if (op == "layout")
      pan = style[3].toInt();
    if (op == "layout" && anchor >= Position)
      offset = (anchor - Position) * height(index) / 1000000.;
    if (op == "last")
      offset = std::max(0., height(index) - h);
    if (op == "scroll")
      offset += delta;
    if (op == "pan")
      pan += delta;
    if (fit)
      offset = 0;
    while (offset < 0 && index > 0) {
      index--;
      offset += height(index);
    }
    while (index + 1 < doc.numPages() && offset >= height(index)) {
      offset -= height(index);
      index++;
    }
    offset = std::max(0., offset);
    frame = QImage(w, h, QImage::Format_RGBA8888);
    frame.fill(QColor("#e4e2dd"));
    QPainter painter(&frame);
    layers.clear();
    Array visible;
    QString text;
    double y = 0, firstHeight = 1;
    for (int i = index; i < doc.numPages() && y < h && i < index + 32; i++) {
      auto page = doc.page(i);
      if (!page)
        return false;
      auto size = dimensions(*page);
      double z = scale(size), pw = size.width() * z, ph = size.height() * z;
      auto *cached = cache.object(i);
      if (!cached) {
        cached = new Cached(*page);
        cache.insert(i, cached);
      }
      const auto &words = cached->words;
      if (i == index) {
        firstHeight = ph + 12;
        if (op == "layout" && anchor >= 0 && anchor < Position) {
          offset = 0;
          for (auto &word : words.words)
            if (word.end > anchor) {
              offset = word.rect.top() * z - 32;
              pan = std::max(0, int(word.rect.left() * z - w / 3));
              break;
            }
        }
        if (fit)
          offset = 0;
        else
          offset = std::clamp(
              offset, 0.,
              std::max(0., firstHeight - (i + 1 == doc.numPages() ? h : 1)));
        y = fit ? (h - ph) / 2. : 6 - offset;
        pan = std::clamp(pan, 0, std::max(0, int(pw - w + 12)));
      }
      double x = pw <= w ? (w - pw) / 2. : 6 - pan;
      QRectF bounds(x, y, pw, ph);
      auto clip = bounds.toAlignedRect().intersected(frame.rect());
      if (!clip.isEmpty() && pw * ph <= 8000000 && pw < 12000 && ph < 12000) {
        if (cached->zoom != z || cached->image.isNull()) {
          cached->image = page->renderToImage(72 * z, 72 * z);
          cached->zoom = z;
        }
        if (cached->image.isNull())
          return false;
        painter.drawImage(QPointF(x, y), cached->image);
      } else if (!clip.isEmpty()) {
        auto img = page->renderToImage(
            72 * z, 72 * z, std::max(0, int(clip.x() - x)),
            std::max(0, int(clip.y() - y)), clip.width(), clip.height());
        if (img.isNull())
          return false;
        painter.drawImage(clip.topLeft(), img);
      }
      Layer layer{i, bounds, words.text, {}, words.words, size};
      for (auto word : words.words) {
        auto r = word.rect;
        word.rect =
            QRectF(x + r.x() * z, y + r.y() * z, r.width() * z, r.height() * z);
        if (word.rect.intersects(QRectF(frame.rect()))) {
          layer.words.append(word);
          text += words.text.mid(word.start, word.end - word.start) + ' ';
        }
      }
      for (auto value : q["marks"].toArray()) {
        auto m = value.toArray();
        if (m.size() < 4 || m[3].toInt() != i)
          continue;
        int a = m[0].toInt(), b = m[1].toInt(), color = m[2].toInt();
        if (color < 1 || color > 5)
          continue;
        // Saved page fractions win; character offsets are the fallback.
        auto area = m.size() > 4 ? m.at(4).toArray() : Array{};
        auto boxes = area.empty() ? rects(layer, a, b) : fromArea(layer, area);
        if (boxes.empty())
          continue;
        if (color != 5)
          visible.append(Array{a, b, boxes, i});
        static const QRgb palette[] = {0,        0xffcb30, 0x42d67e,
                                       0x50b6ff, 0xff729e, 0x16bfaa};
        QColor ink = QColor::fromRgb(palette[color]);
        ink.setAlpha(126);
        painter.setCompositionMode(QPainter::CompositionMode_Multiply);
        for (auto v : boxes) {
          auto r = v.toArray();
          painter.fillRect(QRectF(r[0].toDouble(), r[1].toDouble(),
                                  r[2].toDouble(), r[3].toDouble()),
                           ink);
        }
        painter.setCompositionMode(QPainter::CompositionMode_SourceOver);
      }
      layers.append(std::move(layer));
      y += ph + 12;
      if (fit)
        break;
    }
    painter.end();
    Array placed;
    for (const auto &layer : layers) {
      const auto &b = layer.bounds;
      placed.append(Array{layer.page, b.x(), b.y(), b.width(), b.height()});
    }
    report = {
        {"words", placed},
        {"section", index},
        {"pan", pan},
        {"widthPercent",
         int(std::round(layers.first().bounds.width() * 100 / (w - 20.)))},
        {"anchor", Position + int(std::round(offset / firstHeight * 1000000))},
        {"top", offset < 1},
        {"bottom",
         fit || (index + 1 == doc.numPages() && offset + h >= firstHeight - 1)},
        {"page", index + 1},
        {"count", doc.numPages()},
        {"visible", visible},
        {"text", text.left(12000)},
        {"boxes", Array{}}};
    return send(report, frame);
  }
  explicit View(Document &d) : doc(d) {}
};
int main(int argc, char **argv) {
  QCoreApplication app(argc, argv);
  if (!limitMemory(1536ULL << 20))
    return 1;
  deadline(25);
  quint32 header;
  if (!std::cin.read(reinterpret_cast<char *>(&header), 4))
    return 1;
  auto n = qFromBigEndian(header);
  if (n > (256u << 20))
    return 1;
  QByteArray bytes(n, Qt::Uninitialized);
  if (!std::cin.read(bytes.data(), n) || !bytes.startsWith("%PDF-"))
    return 2;
  auto doc = Document::loadFromData(bytes);
  if (!doc || doc->isLocked() || doc->numPages() < 1 || doc->numPages() > 10000)
    return 2;
  doc->setRenderHint(Document::Antialiasing, true);
  doc->setRenderHint(Document::TextAntialiasing, true);
  auto args = app.arguments();
  auto mode = args.value(1);
  if (mode == "info") {
    auto p = doc->page(0);
    if (!p)
      return 2;
    dimensions(*p);
    return !send({{"pages", doc->numPages()},
                  {"title", doc->title().simplified().left(512)},
                  {"author", doc->author().simplified().left(256)}});
  }
  if (mode == "text") {
    for (int i = 0; i < doc->numPages(); i++) {
      auto p = doc->page(i);
      if (!p || !send({{"text", Words(*p).text}}))
        return 3;
    }
    return 0;
  }
  if (mode == "cover" || mode == "thumb") {
    int start = args.value(2).toInt(), count = mode == "cover" ? 1 : 6;
    for (int i = start; i < std::min(start + count, doc->numPages()); i++) {
      auto p = doc->page(i);
      if (!p)
        return 3;
      auto img = thumbnail(*p, mode == "cover" ? 380 : 144,
                           mode == "cover" ? 570 : 182);
      if (img.isNull() || !send({{"w", img.width()}, {"h", img.height()}}, img))
        return 3;
    }
    return 0;
  }
  if (mode == "batch") {
    // Request/response service for conversion: "words N" returns positioned
    // text and "render N W H SPLIT" returns an RGBA raster fitted in the box.
    // Landscape pages get a doubled box when SPLIT is 1 so halves stay sharp.
    std::string command;
    if (!send({{"pages", doc->numPages()},
               {"title", doc->title().simplified().left(512)},
               {"author", doc->author().simplified().left(256)}}))
      return 3;
    while (true) {
      deadline(0);
      if (!std::getline(std::cin, command) || command.size() > 128)
        return 0;
      deadline(40);
      auto f = QString::fromStdString(command).split(' ');
      int i = f.value(1).toInt();
      if (i < 0 || i >= doc->numPages())
        return 3;
      auto page = doc->page(i);
      if (!page)
        return 3;
      auto size = dimensions(*page);
      if (f.value(0) == "words") {
        Array words;
        for (const auto &box : page->textList()) {
          auto word = box->text().simplified();
          auto r = box->boundingBox();
          if (word.isEmpty() || words.size() >= 40000)
            continue;
          words.append(Array{r.x(), r.y(), r.width(), r.height(), word});
        }
        if (!send({{"w", size.width()}, {"h", size.height()}, {"words", words}}))
          return 3;
      } else if (f.value(0) == "render") {
        double bw = f.value(2).toInt(), bh = f.value(3).toInt();
        if (bw < 16 || bh < 16 || bw > 4096 || bh > 4096)
          return 3;
        if (f.value(4) == "1" && size.width() > size.height() * 1.2)
          bw *= 2;
        double dpi = 72 * std::min(bw / size.width(), bh / size.height());
        if (size.width() * dpi / 72 * size.height() * dpi / 72 > 40e6)
          return 3;
        auto img = page->renderToImage(dpi, dpi);
        if (img.isNull() || img.width() > 8192 || img.height() > 8192)
          return 3;
        img = img.convertToFormat(QImage::Format_RGBA8888);
        if (!send({{"w", img.width()}, {"h", img.height()}}, img))
          return 3;
      } else
        return 3;
    }
  }
  View view(*doc);
  while (true) {
    deadline(0);
    std::string line;
    if (!std::getline(std::cin, line) || line.size() > (4 << 20))
      return 0;
    deadline(20);
    if (!view.paint(
            QJsonDocument::fromJson(QByteArray::fromStdString(line)).object()))
      return 4;
  }
}