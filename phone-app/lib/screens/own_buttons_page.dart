/// Make, change and delete the person's own buttons.
library;

import 'package:flutter/material.dart';

import '../state/app_controller.dart';
import '../state/own_buttons.dart';
import '../theme/app_theme.dart';
import '../widgets/brand_widgets.dart';

class OwnButtonsPage extends StatelessWidget {
  const OwnButtonsPage({super.key, required this.controller});

  final AppController controller;

  void _edit(BuildContext context, OwnButton? button) =>
      Navigator.of(context).push(
        MaterialPageRoute<void>(
          builder: (_) => _EditButtonPage(controller: controller, old: button),
        ),
      );

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: controller,
    builder: (context, _) {
      final s = controller.strings;
      final type = Theme.of(context).textTheme;
      final buttons = controller.ownButtons;
      return Scaffold(
        appBar: AppBar(title: Text(s.ownButtons)),
        body: ListView(
          padding: const EdgeInsets.fromLTRB(
            Gap.edge,
            Gap.xs,
            Gap.edge,
            Gap.xl,
          ),
          children: [
            Text(
              s.buttonsIntro,
              style: type.bodyMedium!.copyWith(color: context.look.dim),
            ),
            const SizedBox(height: Gap.l),
            if (buttons.isEmpty)
              Text(s.noButtonsYet)
            else
              for (final button in buttons) ...[
                ListTile(
                  title: Text(button.name),
                  subtitle: Text(
                    button.lines.join(', '),
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                  ),
                  trailing: const Icon(Icons.chevron_right),
                  onTap: () => _edit(context, button),
                ),
                const Divider(),
              ],
          ],
        ),
        bottomNavigationBar: buttons.length >= OwnButton.mostButtons
            ? null
            : SafeArea(
                child: Padding(
                  padding: const EdgeInsets.fromLTRB(
                    Gap.edge,
                    Gap.s,
                    Gap.edge,
                    Gap.l,
                  ),
                  child: FilledButton(
                    onPressed: () => _edit(context, null),
                    child: Text(s.newButton),
                  ),
                ),
              ),
      );
    },
  );
}

class _EditButtonPage extends StatefulWidget {
  const _EditButtonPage({required this.controller, required this.old});

  final AppController controller;
  final OwnButton? old;

  @override
  State<_EditButtonPage> createState() => _EditButtonPageState();
}

class _EditButtonPageState extends State<_EditButtonPage> {
  late final _name = TextEditingController(text: widget.old?.name);
  late final _lines = TextEditingController(text: widget.old?.lines.join('\n'));
  bool _missing = false;

  @override
  void dispose() {
    _name.dispose();
    _lines.dispose();
    super.dispose();
  }

  void _save() {
    final button = OwnButton(
      id:
          widget.old?.id ??
          DateTime.now().microsecondsSinceEpoch.toRadixString(36),
      name: _name.text.trim(),
      lines: OwnButton.linesOf(_lines.text),
    );
    if (button.name.isEmpty || button.lines.isEmpty) {
      setState(() => _missing = true);
      return;
    }
    widget.controller.saveButton(button);
    Navigator.of(context).pop();
  }

  Future<void> _delete() async {
    final s = widget.controller.strings;
    final yes = await askFirst(
      context,
      title: s.deleteButton(widget.old!.name),
      yes: s.delete,
      no: s.cancel,
    );
    if (!yes || !mounted) return;
    widget.controller.deleteButton(widget.old!);
    Navigator.of(context).pop();
  }

  @override
  Widget build(BuildContext context) {
    final s = widget.controller.strings;
    final type = Theme.of(context).textTheme;
    return Scaffold(
      appBar: AppBar(
        title: Text(widget.old == null ? s.newButton : s.editButton),
        actions: [
          if (widget.old != null)
            IconButton(
              tooltip: s.delete,
              icon: const Icon(Icons.delete_outline),
              onPressed: _delete,
            ),
          const SizedBox(width: Gap.s),
        ],
      ),
      body: ListView(
        padding: const EdgeInsets.fromLTRB(Gap.edge, Gap.s, Gap.edge, Gap.xl),
        children: [
          Text(s.buttonName, style: type.titleSmall),
          const SizedBox(height: Gap.s),
          TextField(
            controller: _name,
            maxLength: 24,
            textCapitalization: TextCapitalization.sentences,
            decoration: InputDecoration(hintText: s.buttonNameHint),
          ),
          const SizedBox(height: Gap.l),
          Text(s.buttonLines, style: type.titleSmall),
          const SizedBox(height: Gap.s),
          TextField(
            controller: _lines,
            minLines: 5,
            maxLines: OwnButton.mostLines,
            decoration: InputDecoration(
              hintText: s.buttonLinesHint,
              hintMaxLines: 4,
              errorText: _missing ? s.buttonNeedsBoth : null,
            ),
          ),
        ],
      ),
      bottomNavigationBar: SafeArea(
        child: Padding(
          padding: EdgeInsets.fromLTRB(
            Gap.edge,
            Gap.s,
            Gap.edge,
            Gap.l + MediaQuery.viewInsetsOf(context).bottom,
          ),
          child: FilledButton(onPressed: _save, child: Text(s.save)),
        ),
      ),
    );
  }
}
