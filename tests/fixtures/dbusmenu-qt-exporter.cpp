#include <cstdio>

#include <QAction>
#include <QApplication>
#include <QDBusConnection>
#include <QFile>
#include <QKeySequence>
#include <QMenu>
#include <QTextStream>
#include <QTimer>

#include <dbusmenuexporter.h>

int main(int argc, char **argv)
{
    QApplication::setAttribute(Qt::AA_DontShowIconsInMenus, false);
    QApplication app(argc, argv);
    if (argc < 2) {
        return 2;
    }

    const QString markerPath = QString::fromLocal8Bit(argv[1]);
    const QDBusConnection bus = QDBusConnection::sessionBus();
    if (!bus.registerService(QStringLiteral("com.example.GlobalMenuQtExporter"))) {
        return 3;
    }

    QMenu root;
    QAction *openAction = root.addAction(QStringLiteral("Open"));
    openAction->setShortcut(QKeySequence(Qt::CTRL | Qt::Key_O));
    QObject::connect(openAction, &QAction::triggered, &app, [markerPath]() {
        QFile marker(markerPath);
        if (marker.open(QIODevice::WriteOnly | QIODevice::Truncate)) {
            marker.write("clicked");
        }
    });

    QMenu *toolsMenu = root.addMenu(QStringLiteral("Tools"));
    QObject::connect(toolsMenu, &QMenu::aboutToShow, toolsMenu, [toolsMenu]() {
        if (toolsMenu->actions().isEmpty()) {
            toolsMenu->addAction(QStringLiteral("Inspect"));
        }
    });

    QAction *toggleAction = root.addAction(QStringLiteral("Toggle"));
    toggleAction->setCheckable(true);
    toggleAction->setChecked(true);

    QAction *disabledAction = root.addAction(QStringLiteral("Disabled"));
    disabledAction->setEnabled(false);

    DBusMenuExporter exporter(QStringLiteral("/com/example/GlobalMenu"), &root, bus);

    QTextStream(stdout) << "READY" << Qt::endl;
    QTimer::singleShot(30000, &app, &QCoreApplication::quit);
    return app.exec();
}
