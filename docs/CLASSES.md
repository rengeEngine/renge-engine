# Classes in scripts

Scripts can declare classes. This is Luau's own `class`, which upstream still
calls experimental: its syntax may change when the engine's Luau is updated.

```lua
open class Animal
	public name: string
	private _health: number

	function __init(self, name: string)
		self.name = name
		self._health = 100
	end

	function hurt(self, amount: number)
		self._health -= amount
	end

	function speak(self): string
		return `{self.name} makes a sound`
	end
end

class Dog extends Animal
	function __init(self)
		Animal.__init(self, "Rex")
	end

	function speak(self): string
		return Animal.speak(self) .. ": woof"
	end
end

local dog = Dog()
print(dog:speak())
```

| | |
|---|---|
| Make an object | `Dog()`: there is no `new` |
| Constructor | `function __init(self, …)`. It may wait (`task.wait`, `WaitForChild`) |
| Without a constructor | `Point({x = 1, y = 2})` fills in the public fields |
| Fields | `public name: Type`, `private _name: Type`. A private name starts with `_`, a public one doesn't. The type may be left out |
| Methods | `function name(self, …)`, called with `:`. `private function _name(self)` for the class's own |
| Static functions | leave out `self`, call with `.`: `Dog.create()` |
| Inherit | `class Dog extends Animal`. The parent must be `open` |
| The parent's version | `Animal.speak(self)`, `Animal.__init(self, …)`: there is no `super` |
| Operators | `__add`, `__eq`, `__tostring`, `__call`… as methods |
| What is it | `class.isinstance(dog, Animal)`, `class.classof(dog) == Dog`; `typeof(dog)` is `"object"` |

Reading or setting a member the class doesn't have is an error, so a misspelt
field shows up at once. `class`, `open`, `public`, `private` and `extends` are
still fine as names of your own.

## Several scripts

Return the class from a ModuleScript:

```lua
class Door
	…
end
return Door
```

`local Door = require(script.Parent.Door)` then works like any class, and another
class can extend it if it is `open`.

## Limits

- A class is declared at the top level of a script, not in a function or block.
- A field has no default in its declaration; set it in `__init`.
- A child class can't declare a field its parent has.
- A class whose parent has a constructor needs one too, and so does a class with
  private fields.
- There are no getters and setters, interfaces or `protected`.
- Objects don't go through RemoteEvents, RemoteFunctions or
  DataStores. Send a plain table of what the other side needs.
- StyLua (2.5.2) can't format a script with a class in it: it stops with an error
  and leaves the file alone. luau-lsp knows classes ([NEOVIM.md](NEOVIM.md)).
