/// Everything the PC can do without AI, with a search. A tap brings
/// its example to the text box.
library;

import 'package:flutter/material.dart';

import '../command_catalog.dart';
import '../state/app_controller.dart';
import '../theme/app_theme.dart';

class CommandsPage extends StatefulWidget {
  const CommandsPage({super.key, required this.controller});

  final AppController controller;

  @override
  State<CommandsPage> createState() => _CommandsPageState();
}

class _CommandsPageState extends State<CommandsPage> {
  String _query = '';

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: widget.controller,
    builder: (context, _) {
      final controller = widget.controller;
      final s = controller.strings;
      final type = Theme.of(context).textTheme;
      final all = controller.catalog;
      String what(CatalogEntry e) =>
          (s.isBangla ? catalogInBangla[e.name] : null) ??
          (e.description.isEmpty ? e.name : e.description);
      final found = [
        for (final e in all)
          if (_query.isEmpty ||
              '${e.name} ${what(e)} ${e.description} ${e.example}'
                  .toLowerCase()
                  .contains(_query))
            e,
      ];
      return Scaffold(
        appBar: AppBar(title: Text(s.allCommands)),
        body: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(
                Gap.edge,
                Gap.xs,
                Gap.edge,
                Gap.s,
              ),
              child: TextField(
                onChanged: (text) =>
                    setState(() => _query = text.trim().toLowerCase()),
                decoration: InputDecoration(
                  hintText: s.searchCommands,
                  prefixIcon: const Icon(Icons.search),
                ),
              ),
            ),
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: Gap.edge),
              child: Text(
                found.isEmpty
                    ? s.noCommandFound
                    : controller.catalogFromPc
                    ? s.commandsFromPc(all.length)
                    : s.commandsBuiltIn(all.length),
                style: type.bodySmall,
              ),
            ),
            Expanded(
              child: ListView.separated(
                padding: const EdgeInsets.fromLTRB(
                  Gap.edge,
                  Gap.s,
                  Gap.edge,
                  Gap.xl,
                ),
                itemCount: found.length,
                separatorBuilder: (_, _) => const Divider(),
                itemBuilder: (context, index) {
                  final entry = found[index];
                  final example = entry.firstExample;
                  return ListTile(
                    title: Text(what(entry)),
                    subtitle: example == null ? null : Text(example),
                    onTap: example == null
                        ? null
                        : () => Navigator.of(context).pop(example),
                  );
                },
              ),
            ),
          ],
        ),
      );
    },
  );
}
